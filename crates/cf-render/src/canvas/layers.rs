//! Compositing for the video editor: images clipped to a shape at an opacity (a round webcam
//! bubble, rounded screen footage) and faded groups of drawing (layers).

use std::mem::ManuallyDrop;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_BRUSH_PROPERTIES1, D2D1_EXTEND_MODE_CLAMP,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1,
    D2D1_ROUNDED_RECT, ID2D1BitmapBrush1,
};
use windows_numerics::Matrix3x2;

use super::shapes::ellipse;
use super::{Canvas, RectF};
use crate::GpuImage;

/// Opacity from which [`Canvas::with_opacity`] skips the layer: the difference is invisible.
const OPAQUE: f32 = 0.999;

/// How [`Canvas::draw_image_masked`] clips the image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ImageMask {
    /// The whole rectangle.
    None,
    /// The ellipse inscribed in the destination (a round webcam bubble).
    Ellipse,
    /// A rounded rectangle with this corner radius (in the current transform's units).
    Rounded(f32),
}

// SAFETY (every method): as for the `Canvas` impl in the parent module — the context is
// between BeginDraw and EndDraw and every argument is valid for the duration of the call.
// The image brush is created on this context, so it belongs to the same device as the image.
impl Canvas<'_> {
    /// Draws `src` of `image` (whole image when `None`) scaled into `dest`, clipped to
    /// `mask`, at `opacity` (0–1), with linear sampling. `dest` is in the current transform's
    /// coordinates (see [`Self::set_transform`]). Draws nothing for empty rectangles.
    // Six counting `self`: the same image/dest/src triple as `draw_image`, plus mask and
    // opacity; a parameter struct would only wrap this call (the editor calls it per layer).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_image_masked(
        &self,
        image: &GpuImage,
        dest: RectF,
        src: Option<RectF>,
        mask: ImageMask,
        opacity: f32,
    ) {
        #[allow(clippy::cast_precision_loss)] // image sizes are far below f32's exact range
        let src = src.unwrap_or(RectF::new(
            0.0,
            0.0,
            image.width() as f32,
            image.height() as f32,
        ));
        if !dest.is_positive() || !src.is_positive() {
            return;
        }
        let Some(brush) = self.image_brush(image) else {
            return;
        };
        let transform = src_to_dest(src, dest);
        // SAFETY: see above.
        unsafe {
            brush.SetTransform(&raw const transform);
            brush.SetOpacity(opacity.clamp(0.0, 1.0));
        }
        self.fill_masked(&brush, dest, mask);
        // Release the bitmap so the cached brush never keeps an image alive.
        // SAFETY: see above.
        unsafe { brush.SetBitmap(None) };
    }

    /// Runs `paint` with everything it draws faded to `opacity` (0–1), composited as one
    /// group, so overlaps inside it do not show through each other. At full opacity it just
    /// calls `paint`.
    pub fn with_opacity(&self, opacity: f32, paint: impl FnOnce()) {
        if opacity >= OPAQUE {
            paint();
            return;
        }
        let parameters = D2D1_LAYER_PARAMETERS1 {
            contentBounds: infinite_rect(),
            geometricMask: ManuallyDrop::new(None),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: opacity.clamp(0.0, 1.0),
            opacityBrush: ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };
        // SAFETY: see above; `parameters` outlives the call (it holds no COM references), and
        // the layer is popped right after `paint` (Direct2D creates the layer resource).
        unsafe { self.dc.PushLayer(&raw const parameters, None) };
        paint();
        // SAFETY: balances the PushLayer above.
        unsafe { self.dc.PopLayer() };
    }

    /// The cached image brush pointed at `image`, created on first use.
    fn image_brush(&self, image: &GpuImage) -> Option<ID2D1BitmapBrush1> {
        let mut cached = self.kit.image_brush.borrow_mut();
        if let Some(brush) = cached.as_ref() {
            // SAFETY: see above.
            unsafe { brush.SetBitmap(&image.bitmap) };
            return Some(brush.clone());
        }
        let properties = D2D1_BITMAP_BRUSH_PROPERTIES1 {
            extendModeX: D2D1_EXTEND_MODE_CLAMP,
            extendModeY: D2D1_EXTEND_MODE_CLAMP,
            interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
        };
        // SAFETY: see above; `properties` outlives the call.
        let brush = unsafe {
            self.dc
                .CreateBitmapBrush(&image.bitmap, Some(&raw const properties), None)
        };
        match brush {
            Ok(brush) => Some(cached.insert(brush).clone()),
            Err(err) => {
                tracing::warn!("cannot create image brush: {err}");
                None
            }
        }
    }

    fn fill_masked(&self, brush: &ID2D1BitmapBrush1, dest: RectF, mask: ImageMask) {
        match mask {
            ImageMask::None => {
                let rect = dest.d2d();
                // SAFETY: see above.
                unsafe { self.dc.FillRectangle(&raw const rect, brush) };
            }
            ImageMask::Ellipse => {
                let ellipse = ellipse(dest);
                // SAFETY: see above.
                unsafe { self.dc.FillEllipse(&raw const ellipse, brush) };
            }
            ImageMask::Rounded(radius) => {
                let radius = radius.max(0.0).min(dest.w.min(dest.h) / 2.0);
                let rounded = D2D1_ROUNDED_RECT {
                    rect: dest.d2d(),
                    radiusX: radius,
                    radiusY: radius,
                };
                // SAFETY: see above.
                unsafe { self.dc.FillRoundedRectangle(&raw const rounded, brush) };
            }
        }
    }
}

/// The brush transform mapping image pixels in `src` onto `dest`. The context's own transform
/// then applies on top, as for any geometry.
fn src_to_dest(src: RectF, dest: RectF) -> Matrix3x2 {
    let sx = dest.w / src.w;
    let sy = dest.h / src.h;
    Matrix3x2 {
        M11: sx,
        M12: 0.0,
        M21: 0.0,
        M22: sy,
        M31: dest.x - src.x * sx,
        M32: dest.y - src.y * sy,
    }
}

/// `D2D1::InfiniteRect()`: a layer whose content is not bounded.
const fn infinite_rect() -> D2D_RECT_F {
    D2D_RECT_F {
        left: -f32::MAX,
        top: -f32::MAX,
        right: f32::MAX,
        bottom: f32::MAX,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(m: &Matrix3x2, p: (f32, f32)) -> (f32, f32) {
        (
            p.0 * m.M11 + p.1 * m.M21 + m.M31,
            p.0 * m.M12 + p.1 * m.M22 + m.M32,
        )
    }

    #[test]
    fn brush_transform_maps_src_corners_onto_dest_corners() {
        let src = RectF::new(10.0, 20.0, 100.0, 50.0);
        let dest = RectF::new(300.0, 400.0, 50.0, 100.0);
        let m = src_to_dest(src, dest);
        assert_eq!(apply(&m, (10.0, 20.0)), (300.0, 400.0));
        assert_eq!(apply(&m, (110.0, 70.0)), (350.0, 500.0));
    }
}
