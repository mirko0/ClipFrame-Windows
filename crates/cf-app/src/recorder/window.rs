//! The recording bar's window: placed next to the recorded area, always on top, kept out
//! of the recording, draggable by its empty parts.

use cf_core::geometry::Rect;
use cf_render::{Gpu, WindowSurface};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event_loop::ActiveEventLoop;
use winit::platform::windows::WindowAttributesExtWindows as _;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowLevel};

use super::bar::{self, BarState, Features};
use crate::skin::Palette;

/// Space between the recorded area and the bar.
const MARGIN: i32 = 10;

pub struct BarWindow {
    // Field order matters: the surface must be released before its window.
    surface: WindowSurface,
    pub window: Window,
    pub scale: f32,
    features: Features,
}

impl BarWindow {
    pub fn open(
        event_loop: &ActiveEventLoop,
        gpu: &Gpu,
        area: Rect,
        work: Rect,
        features: Features,
    ) -> anyhow::Result<Self> {
        let attributes = Window::default_attributes()
            .with_title("ClipFrame recording")
            .with_decorations(false)
            .with_resizable(false)
            .with_visible(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_position(PhysicalPosition::new(area.x, area.y))
            .with_skip_taskbar(true);
        let window = event_loop.create_window(attributes)?;
        #[allow(clippy::cast_possible_truncation)] // UI scales are small
        let scale = window.scale_factor() as f32;
        let (w, h) = bar::size(features, scale);
        let _ = window.request_inner_size(PhysicalSize::new(w, h));
        let (x, y) = place(area, work, (w, h));
        window.set_outer_position(PhysicalPosition::new(x, y));
        if !cf_platform::record_frame::exclude_from_capture(hwnd(&window)) {
            tracing::warn!("this Windows version shows the recording bar in recordings");
        }
        window.set_visible(true);
        let surface = WindowSurface::new(gpu, &window, (w, h), 13.0 * scale)?;
        Ok(Self {
            surface,
            window,
            scale,
            features,
        })
    }

    pub fn paint(&self, gpu: &Gpu, state: &BarState, palette: &Palette) {
        let result = self
            .surface
            .draw(gpu, |canvas| bar::paint(canvas, state, palette, self.scale));
        if let Err(err) = result {
            tracing::warn!("could not draw the recording bar: {err:#}");
        }
    }

    pub fn resize(&mut self, size: PhysicalSize<u32>) {
        if let Err(err) = self.surface.resize((size.width, size.height)) {
            tracing::warn!("could not resize the recording bar: {err:#}");
        }
    }

    pub fn hit(&self, p: (f32, f32)) -> Option<bar::Button> {
        bar::hit(self.features, self.scale, p)
    }
}

/// Below the area if there is room, else above it, else inside its bottom edge (the bar
/// never shows in the recording either way); centred and kept on the monitor.
fn place(area: Rect, work: Rect, (w, h): (u32, u32)) -> (i32, i32) {
    let (w, h) = (i32::try_from(w).unwrap_or(0), i32::try_from(h).unwrap_or(0));
    let x = (area.x + area.width / 2 - w / 2).clamp(work.x, (work.right() - w).max(work.x));
    let y = if area.bottom() + MARGIN + h <= work.bottom() {
        area.bottom() + MARGIN
    } else if area.y - MARGIN - h >= work.y {
        area.y - MARGIN - h
    } else {
        (area.bottom() - h - 3 * MARGIN).max(work.y)
    };
    (x, y)
}

/// The window's `HWND` value (0 when unknown).
pub fn hwnd(window: &Window) -> isize {
    match window.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Rect = Rect::new(0, 0, 1920, 1040);

    #[test]
    fn bar_goes_below_then_above_then_inside() {
        assert_eq!(
            place(Rect::new(100, 100, 400, 300), WORK, (200, 44)),
            (200, 410)
        );
        assert_eq!(
            place(Rect::new(100, 900, 400, 120), WORK, (200, 44)),
            (200, 846)
        );
        assert_eq!(
            place(Rect::new(0, 0, 1920, 1080), WORK, (200, 44)),
            (860, 1006)
        );
    }

    #[test]
    fn bar_stays_on_the_monitor() {
        assert_eq!(place(Rect::new(1900, 100, 20, 20), WORK, (200, 44)).0, 1720);
    }
}
