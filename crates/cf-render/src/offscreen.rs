//! Rendering into a bitmap and reading it back (exporting an edited capture, or every frame
//! of an exported video through a reused [`Offscreen`] target).

use std::mem::ManuallyDrop;

use cf_core::image::Image;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_CPU_READ,
    D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_MAP_OPTIONS_READ, ID2D1Bitmap1, ID2D1DeviceContext,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

use windows_numerics::Matrix3x2;

use crate::canvas::Canvas;
use crate::kit::Kit;
use crate::{Gpu, GpuError};

/// Paints `width × height` pixels with `paint` on the GPU and returns them as an image.
///
/// # Errors
/// [`GpuError`] when the size exceeds the GPU's bitmap limit or a call fails.
pub fn render_to_image(
    gpu: &Gpu,
    size: (u32, u32),
    paint: impl FnOnce(&Canvas<'_>),
) -> Result<Image, GpuError> {
    let mut pixels = Vec::new();
    Offscreen::new(gpu, size)?.render(gpu, paint, &mut pixels)?;
    Image::from_bgra(size.0, size.1, pixels).ok_or_else(|| GpuError(E_FAIL.into()))
}

/// An offscreen target of fixed size, reused for every frame (video export).
#[derive(Debug)]
pub struct Offscreen {
    dc: ID2D1DeviceContext,
    kit: Kit,
    /// What frames are drawn into.
    target: ID2D1Bitmap1,
    /// CPU-mappable copy of `target`, read after each frame.
    readback: ID2D1Bitmap1,
    size: (u32, u32),
}

impl Offscreen {
    /// Creates the target and read-back bitmaps once.
    ///
    /// # Errors
    /// [`GpuError`] when the size exceeds the GPU's bitmap limit or a call fails.
    pub fn new(gpu: &Gpu, size: (u32, u32)) -> Result<Self, GpuError> {
        // SAFETY: plain factory call on a valid device.
        let dc = unsafe {
            gpu.d2d
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?
        };
        let kit = Kit::new(gpu, &dc, 13.0)?;
        let target = create_bitmap(
            &dc,
            size,
            D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        )?;
        let readback = create_bitmap(
            &dc,
            size,
            D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        )?;
        // SAFETY: the target is a TARGET bitmap created on this context.
        unsafe { dc.SetTarget(&target) };
        Ok(Self {
            dc,
            kit,
            target,
            readback,
            size,
        })
    }

    /// Its size.
    pub const fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Paints a frame, starting from transparent, and copies it into `out` (resized to
    /// `width * height * 4`: tightly packed premultiplied BGRA, top-down). `out` is reused
    /// between frames, so there is no per-frame allocation. `gpu` must be the device this
    /// target was created on.
    ///
    /// # Errors
    /// [`GpuError`] when drawing, copying or mapping fails (e.g. the GPU was reset).
    pub fn render(
        &self,
        gpu: &Gpu,
        paint: impl FnOnce(&Canvas<'_>),
        out: &mut Vec<u8>,
    ) -> Result<(), GpuError> {
        let identity = Matrix3x2::identity();
        // SAFETY: the context's target is set (in `new`); BeginDraw/EndDraw are paired, and the
        // transform is reset so a previous frame's mapping does not leak into this one.
        unsafe {
            self.dc.BeginDraw();
            self.dc.SetTransform(&raw const identity);
            self.dc.Clear(None);
        }
        paint(&Canvas::new(&self.dc, &self.kit, gpu, self.size));
        // SAFETY: see above.
        unsafe { self.dc.EndDraw(None, None)? };
        // SAFETY: both bitmaps have the same size and format and belong to this device.
        unsafe { self.readback.CopyFromBitmap(None, &self.target, None)? };
        read_pixels(&self.readback, self.size, out)
    }
}

fn create_bitmap(
    dc: &ID2D1DeviceContext,
    size: (u32, u32),
    options: D2D1_BITMAP_OPTIONS,
) -> Result<ID2D1Bitmap1, GpuError> {
    let properties = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: options,
        colorContext: ManuallyDrop::new(None),
    };
    let size = D2D_SIZE_U {
        width: size.0.max(1),
        height: size.1.max(1),
    };
    // SAFETY: no source data; the properties outlive the call.
    Ok(unsafe { dc.CreateBitmap(size, None, 0, &raw const properties)? })
}

/// Copies the mapped rows of `bitmap` into `out`, dropping the GPU's row padding.
fn read_pixels(bitmap: &ID2D1Bitmap1, size: (u32, u32), out: &mut Vec<u8>) -> Result<(), GpuError> {
    let row = size.0 as usize * 4;
    out.clear();
    out.reserve(row * size.1 as usize);
    // SAFETY: a CPU_READ bitmap may be mapped for reading; while mapped, `bits` points to
    // `pitch * height` readable bytes (pitch ≥ row). It is unmapped before returning.
    unsafe {
        let mapped = bitmap.Map(D2D1_MAP_OPTIONS_READ)?;
        let pitch = mapped.pitch as usize;
        for y in 0..size.1 as usize {
            let start = mapped.bits.add(y * pitch);
            out.extend_from_slice(std::slice::from_raw_parts(start, row));
        }
        bitmap.Unmap()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::{Color, GpuImage, ImageMask, RectF};

    const SIZE: u32 = 32;

    fn alpha(pixels: &[u8], x: u32, y: u32) -> u8 {
        pixels[((y * SIZE + x) * 4 + 3) as usize]
    }

    fn white_image(gpu: &Gpu) -> GpuImage {
        let image = GpuImage::blank(gpu, 8, 8).unwrap();
        image.update(&[255; 8 * 8 * 4], 8 * 4).unwrap();
        image
    }

    #[test]
    #[ignore = "needs a GPU or WARP"]
    fn ellipse_mask_leaves_corners_transparent() {
        let gpu = Gpu::new().unwrap();
        let image = white_image(&gpu);
        let offscreen = Offscreen::new(&gpu, (SIZE, SIZE)).unwrap();
        let mut pixels = Vec::new();
        let dest = RectF::new(0.0, 0.0, 32.0, 32.0);

        offscreen
            .render(
                &gpu,
                |canvas| canvas.draw_image_masked(&image, dest, None, ImageMask::Ellipse, 1.0),
                &mut pixels,
            )
            .unwrap();

        assert_eq!(pixels.len(), (SIZE * SIZE * 4) as usize);
        assert_eq!(alpha(&pixels, 0, 0), 0);
        assert_eq!(alpha(&pixels, 16, 16), 255);
    }

    #[test]
    #[ignore = "needs a GPU or WARP"]
    fn masked_image_follows_the_canvas_transform() {
        let gpu = Gpu::new().unwrap();
        let image = white_image(&gpu);
        let offscreen = Offscreen::new(&gpu, (SIZE, SIZE)).unwrap();
        let mut pixels = Vec::new();
        let dest = RectF::new(0.0, 0.0, 8.0, 8.0);

        offscreen
            .render(
                &gpu,
                |canvas| {
                    canvas.set_transform(2.0, (16.0, 16.0));
                    canvas.draw_image_masked(&image, dest, None, ImageMask::Rounded(2.0), 1.0);
                },
                &mut pixels,
            )
            .unwrap();

        assert_eq!(alpha(&pixels, 8, 8), 0);
        assert_eq!(alpha(&pixels, 24, 24), 255);
    }

    #[test]
    #[ignore = "needs a GPU or WARP"]
    fn with_opacity_halves_alpha() {
        let gpu = Gpu::new().unwrap();
        let offscreen = Offscreen::new(&gpu, (SIZE, SIZE)).unwrap();
        let mut pixels = Vec::new();
        let all = RectF::new(0.0, 0.0, 32.0, 32.0);

        offscreen
            .render(
                &gpu,
                |canvas| {
                    canvas.with_opacity(0.5, || canvas.fill_rect(all, Color::rgba8(0, 0, 0, 255)));
                },
                &mut pixels,
            )
            .unwrap();

        assert!(alpha(&pixels, 16, 16).abs_diff(128) <= 2);
    }

    #[test]
    #[ignore = "needs a GPU or WARP"]
    fn each_frame_starts_transparent() {
        let gpu = Gpu::new().unwrap();
        let offscreen = Offscreen::new(&gpu, (SIZE, SIZE)).unwrap();
        let mut pixels = Vec::new();
        let all = RectF::new(0.0, 0.0, 32.0, 32.0);
        offscreen
            .render(
                &gpu,
                |canvas| canvas.fill_rect(all, Color::rgba8(0, 0, 0, 255)),
                &mut pixels,
            )
            .unwrap();

        offscreen.render(&gpu, |_| {}, &mut pixels).unwrap();

        assert_eq!(alpha(&pixels, 16, 16), 0);
    }
}
