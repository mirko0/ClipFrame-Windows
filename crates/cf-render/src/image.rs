//! Captured images uploaded to the GPU, and updatable images (video frames).

use std::mem::ManuallyDrop;

use cf_core::image::Image;
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1, ID2D1Bitmap1,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

use crate::{Gpu, GpuError};

/// A BGRA image living in GPU memory, drawable on any window of the same [`Gpu`].
#[derive(Debug, Clone)]
pub struct GpuImage {
    pub(crate) bitmap: ID2D1Bitmap1,
    width: u32,
    height: u32,
}

impl GpuImage {
    /// Uploads `image` — its BGRA layout is Direct2D's native format, so no conversion.
    ///
    /// Captures are opaque (alpha 255) or fully transparent in gaps (all zero), so the bytes
    /// are already valid premultiplied alpha.
    ///
    /// # Errors
    /// [`GpuError`] when the bitmap cannot be created (e.g. larger than the GPU allows).
    pub fn upload(gpu: &Gpu, image: &Image) -> Result<Self, GpuError> {
        Self::create(
            gpu,
            (image.width(), image.height()),
            image.bgra(),
            image.stride(),
        )
    }

    /// A blank (transparent) image of `width × height` to be filled with [`Self::update`].
    ///
    /// # Errors
    /// [`GpuError`] when the bitmap cannot be created (e.g. larger than the GPU allows).
    pub fn blank(gpu: &Gpu, width: u32, height: u32) -> Result<Self, GpuError> {
        let stride = width as usize * 4;
        // Direct2D leaves a bitmap created without data undefined, so start from zeros
        // (transparent black). This runs once per image, not per frame.
        let zeros = vec![0_u8; stride * height as usize];
        Self::create(gpu, (width, height), &zeros, stride)
    }

    /// Replaces the pixels: `bgra` is premultiplied BGRA (opaque video frames qualify),
    /// top-down, rows `stride` bytes apart, covering the whole image.
    ///
    /// # Errors
    /// [`GpuError`] (`E_INVALIDARG`) when `bgra` is too short for the image or `stride` is
    /// shorter than a row; [`GpuError`] when the copy fails.
    pub fn update(&self, bgra: &[u8], stride: usize) -> Result<(), GpuError> {
        check_layout(bgra.len(), stride, (self.width, self.height))?;
        let pitch = u32::try_from(stride).map_err(|_| GpuError(E_INVALIDARG.into()))?;
        // SAFETY: `check_layout` guarantees `bgra` covers `height` rows of `width * 4` bytes
        // spaced `stride` apart; it is only read during the call.
        unsafe {
            self.bitmap
                .CopyFromMemory(None, bgra.as_ptr().cast(), pitch)?;
        }
        Ok(())
    }

    /// Width in pixels.
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    pub const fn height(&self) -> u32 {
        self.height
    }

    fn create(gpu: &Gpu, size: (u32, u32), bgra: &[u8], stride: usize) -> Result<Self, GpuError> {
        check_layout(bgra.len(), stride, size)?;
        let properties = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
            colorContext: ManuallyDrop::new(None),
        };
        let d2d_size = D2D_SIZE_U {
            width: size.0,
            height: size.1,
        };
        let pitch = u32::try_from(stride).map_err(|_| GpuError(E_INVALIDARG.into()))?;
        // SAFETY: `check_layout` guarantees the source covers `height` rows of `width * 4`
        // bytes spaced `pitch` apart; it is only read during the call.
        let bitmap = unsafe {
            gpu.resources.CreateBitmap(
                d2d_size,
                Some(bgra.as_ptr().cast()),
                pitch,
                &raw const properties,
            )?
        };
        Ok(Self {
            bitmap,
            width: size.0,
            height: size.1,
        })
    }
}

/// Checks that `len` bytes hold `size.1` rows of `size.0` BGRA pixels spaced `stride` apart.
fn check_layout(len: usize, stride: usize, size: (u32, u32)) -> Result<(), GpuError> {
    if layout_fits(len, stride, size) {
        Ok(())
    } else {
        Err(GpuError(E_INVALIDARG.into()))
    }
}

fn layout_fits(len: usize, stride: usize, size: (u32, u32)) -> bool {
    let row = size.0 as usize * 4;
    let Some(rows) = (size.1 as usize).checked_sub(1) else {
        return true; // no rows to read
    };
    stride >= row
        && rows
            .checked_mul(stride)
            .and_then(|n| n.checked_add(row))
            .is_some_and(|needed| len >= needed)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn layout_accepts_exact_and_padded_buffers() {
        assert!(layout_fits(4 * 2 * 3, 8, (2, 3)));
        // The last row needs no padding.
        assert!(layout_fits(12 * 2 + 8, 12, (2, 3)));
    }

    #[test]
    fn layout_rejects_short_buffers_and_strides() {
        assert!(!layout_fits(4 * 2 * 3 - 1, 8, (2, 3)));
        assert!(!layout_fits(1000, 7, (2, 3)));
    }

    #[test]
    fn layout_accepts_empty_images() {
        assert!(layout_fits(0, 0, (5, 0)));
    }

    #[test]
    #[ignore = "needs a GPU or WARP"]
    fn update_rejects_a_short_slice() {
        let gpu = Gpu::new().unwrap();
        let image = GpuImage::blank(&gpu, 4, 4).unwrap();
        assert!(image.update(&[0; 16], 16).is_err());
        assert!(image.update(&[0; 64], 16).is_ok());
    }
}
