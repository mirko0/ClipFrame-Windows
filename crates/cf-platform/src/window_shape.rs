//! Non-rectangular windows: clipping a window to an ellipse or a rounded rectangle with a
//! window region ([`SetWindowRgn`](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setwindowrgn)).

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    CreateEllipticRgn, CreateRoundRectRgn, DeleteObject, HRGN, SetWindowRgn,
};

/// Clips the window `hwnd` (an `HWND` value) to the ellipse filling `width` × `height`
/// pixels (`CreateEllipticRgn` + `SetWindowRgn`, which then owns the region). Returns
/// `false` on failure.
pub fn set_ellipse(hwnd: isize, width: i32, height: i32) -> bool {
    let (right, bottom) = far_edges(width, height);
    // SAFETY: creating a region has no preconditions; it is handed to `apply`.
    let region = unsafe { CreateEllipticRgn(0, 0, right, bottom) };
    apply(hwnd, region)
}

/// Clips the window `hwnd` (an `HWND` value) to a `width` × `height` rounded rectangle with
/// corner `radius` (`CreateRoundRectRgn`). Returns `false` on failure.
pub fn set_rounded(hwnd: isize, width: i32, height: i32, radius: i32) -> bool {
    let (right, bottom) = far_edges(width, height);
    let corner = radius.max(0).saturating_mul(2);
    // SAFETY: creating a region has no preconditions; it is handed to `apply`.
    let region = unsafe { CreateRoundRectRgn(0, 0, right, bottom, corner, corner) };
    apply(hwnd, region)
}

/// GDI regions leave out their right and bottom edge, so the bounds are one pixel larger
/// than the shape to cover the last row and column.
fn far_edges(width: i32, height: i32) -> (i32, i32) {
    (width.saturating_add(1), height.saturating_add(1))
}

fn apply(hwnd: isize, region: HRGN) -> bool {
    if region.is_invalid() {
        return false;
    }
    // SAFETY: an invalid window handle only makes the call fail. On success the system
    // owns the region; on failure it is still ours and freed once below.
    unsafe {
        if SetWindowRgn(HWND(hwnd as *mut _), Some(region), true) != 0 {
            return true;
        }
        let _ = DeleteObject(region.into());
    }
    false
}
