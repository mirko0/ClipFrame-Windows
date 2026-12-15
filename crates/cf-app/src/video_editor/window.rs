//! Creating the video editor's window.

use winit::dpi::PhysicalSize;
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

/// Creates the (hidden) editor window, most of the primary work area.
pub fn create(event_loop: &ActiveEventLoop, title: &str) -> anyhow::Result<Window> {
    let attributes = Window::default_attributes()
        .with_title(format!("{title} – ClipFrame"))
        .with_visible(false)
        .with_min_inner_size(PhysicalSize::new(900, 600));
    let window = event_loop.create_window(attributes)?;
    crate::window_icon::apply(&window);
    let scale = window.scale_factor();
    let monitor = window.current_monitor().map(|m| m.size());
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // screen-sized
    let size = monitor.map_or(PhysicalSize::new(1280, 820), |m| {
        PhysicalSize::new(
            (f64::from(m.width) * 0.8).max(900.0 * scale) as u32,
            (f64::from(m.height) * 0.82).max(600.0 * scale) as u32,
        )
    });
    let _ = window.request_inner_size(size);
    if let Some(monitor) = window.current_monitor() {
        let (pos, area) = (monitor.position(), monitor.size());
        #[allow(clippy::cast_possible_wrap)] // screen-sized
        let at = winit::dpi::PhysicalPosition::new(
            pos.x + (area.width as i32 - size.width as i32) / 2,
            pos.y + (area.height as i32 - size.height as i32) / 2,
        );
        window.set_outer_position(at);
    }
    Ok(window)
}

/// The UI scale of `window`'s monitor (1.0 at 100 %).
pub fn scale_of(window: &Window) -> f32 {
    #[allow(clippy::cast_possible_truncation)] // scale factors are small (1.0–4.0)
    let scale = window.scale_factor() as f32;
    scale
}
