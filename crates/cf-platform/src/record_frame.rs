//! Windows that must not appear in screen recordings: a thin frame around the recorded
//! region, and the exclusion that keeps any window (such as the recording bar) out of
//! Windows.Graphics.Capture frames.

use cf_core::geometry::Rect;
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, HBRUSH};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, GetDiskFreeSpaceExW, SetFileAttributesW,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, LWA_ALPHA, RegisterClassExW, SW_SHOWNOACTIVATE,
    SetLayeredWindowAttributes, SetWindowDisplayAffinity, ShowWindow, WDA_EXCLUDEFROMCAPTURE,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{HSTRING, w};

/// Keeps the window `hwnd` (an `HWND` value) out of screen captures and recordings.
/// Returns `false` on Windows versions before 10 2004, where it stays visible in them.
pub fn exclude_from_capture(hwnd: isize) -> bool {
    // SAFETY: an invalid handle only makes the call fail.
    unsafe { SetWindowDisplayAffinity(HWND(hwnd as *mut _), WDA_EXCLUDEFROMCAPTURE) }.is_ok()
}

/// Marks `path` hidden in Explorer.
///
/// # Errors
/// When the attribute can't be set.
pub fn hide(path: &std::path::Path) -> windows::core::Result<()> {
    // SAFETY: the path string lives for the call.
    unsafe { SetFileAttributesW(&HSTRING::from(path.as_os_str()), FILE_ATTRIBUTE_HIDDEN) }
}

/// Bytes free for the current user on the drive holding `path`; `None` when unknown.
pub fn free_bytes(path: &std::path::Path) -> Option<u64> {
    let mut free = 0_u64;
    // SAFETY: the path string lives for the call; `free` is a valid out-pointer.
    unsafe {
        GetDiskFreeSpaceExW(
            &HSTRING::from(path.as_os_str()),
            Some(&raw mut free),
            None,
            None,
        )
    }
    .ok()
    .map(|()| free)
}

/// A coloured frame just outside a screen region: four click-through, topmost strips that
/// recordings never show.
#[derive(Debug)]
pub struct RegionFrame {
    strips: Vec<HWND>,
}

impl RegionFrame {
    /// Shows a frame `thickness` pixels wide around `area` (physical desktop pixels) in
    /// colour `rgb` (`0xRRGGBB`).
    ///
    /// # Errors
    /// When the windows can't be created.
    pub fn show(area: Rect, thickness: i32, rgb: u32) -> windows::core::Result<Self> {
        let class = register(rgb)?;
        let t = thickness;
        let strips = [
            Rect::new(area.x - t, area.y - t, area.width + 2 * t, t),
            Rect::new(area.x - t, area.bottom(), area.width + 2 * t, t),
            Rect::new(area.x - t, area.y, t, area.height),
            Rect::new(area.right(), area.y, t, area.height),
        ];
        let mut frame = Self {
            strips: Vec::with_capacity(4),
        };
        for strip in strips {
            frame.strips.push(strip_window(class, strip)?);
        }
        Ok(frame)
    }
}

impl Drop for RegionFrame {
    fn drop(&mut self) {
        for hwnd in self.strips.drain(..) {
            // SAFETY: created by this thread in `show`, destroyed once.
            let _ = unsafe { DestroyWindow(hwnd) };
        }
    }
}

unsafe extern "system" fn frame_proc(
    hwnd: HWND,
    message: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    // SAFETY: forwarding the arguments Windows passed in unchanged.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

fn register(rgb: u32) -> windows::core::Result<windows::core::PCWSTR> {
    let name = w!("ClipFrame.RecordFrame");
    // COLORREF is 0x00BBGGRR.
    let color = ((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF);
    // SAFETY: plain GDI/module calls; the brush is owned by the class for the process'
    // lifetime (classes are never unregistered).
    unsafe {
        let brush: HBRUSH = CreateSolidBrush(COLORREF(color));
        let class = WNDCLASSEXW {
            cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap_or(0),
            lpfnWndProc: Some(frame_proc),
            hInstance: GetModuleHandleW(None)?.into(),
            hbrBackground: brush,
            lpszClassName: name,
            ..Default::default()
        };
        // Fails harmlessly when already registered by an earlier frame.
        let _ = RegisterClassExW(&raw const class);
    }
    Ok(name)
}

fn strip_window(class: windows::core::PCWSTR, rect: Rect) -> windows::core::Result<HWND> {
    // SAFETY: the class is registered; the window is destroyed by `RegionFrame::drop` on
    // this thread.
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED,
            class,
            None,
            WS_POPUP,
            rect.x,
            rect.y,
            rect.width.max(1),
            rect.height.max(1),
            None,
            None,
            Some(GetModuleHandleW(None)?.into()),
            None,
        )?;
        // Layered + transparent makes the strip click-through; alpha 255 keeps it solid.
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        Ok(hwnd)
    }
}
