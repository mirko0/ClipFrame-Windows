//! A transparent, topmost layered window over the recorded area, for drawing on screen
//! while recording. Screen capture never sees it, so drawings only reach the video when the
//! caller composites them into the frames itself.
//!
//! The window is a plain Win32 window created on the caller's thread: its window procedure
//! runs during that thread's normal message loop (e.g. winit's), and input is reported
//! through the callback given to [`DrawLayer::create`].

use std::cell::Cell;
use std::rc::Rc;

use cf_core::geometry::Rect;
use windows::Win32::Foundation::{
    COLORREF, E_INVALIDARG, GetLastError, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC,
    HGDIOBJ, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWL_EXSTYLE, GWLP_USERDATA, GetWindowLongPtrW,
    GetWindowLongW, HTCLIENT, HWND_TOPMOST, IDC_ARROW, IDC_CROSS, LoadCursorW, RegisterClassExW,
    SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetCursor,
    SetForegroundWindow, SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowLongW, SetWindowPos,
    ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WDA_EXCLUDEFROMCAPTURE, WINDOW_EX_STYLE,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_SETCURSOR, WNDCLASSEXW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, w};

/// `ERROR_CLASS_ALREADY_EXISTS` from `winerror.h`.
const CLASS_ALREADY_EXISTS: u32 = 1410;
const CLASS_NAME: PCWSTR = w!("ClipFrame.DrawLayer");
/// Extended styles that make the layer click-through and never activated.
const PASS_THROUGH: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0);

/// Pointer and key input on the layer, in layer pixels (0,0 = the layer's top-left).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LayerInput {
    /// Left button went down.
    Down {
        /// Horizontal position in layer pixels.
        x: f32,
        /// Vertical position in layer pixels.
        y: f32,
    },
    /// The pointer moved (reported while interactive, button held or not).
    Move {
        /// Horizontal position in layer pixels.
        x: f32,
        /// Vertical position in layer pixels.
        y: f32,
    },
    /// Left button went up.
    Up {
        /// Horizontal position in layer pixels.
        x: f32,
        /// Vertical position in layer pixels.
        y: f32,
    },
    /// Esc was pressed (the layer has keyboard focus while interactive).
    Escape,
}

/// What the window procedure reads; shared between the layer and its window.
struct State {
    on_input: Box<dyn Fn(LayerInput)>,
    interactive: Cell<bool>,
}

/// A transparent, topmost, capture-excluded layered window over a screen area.
///
/// Must be used and dropped on the thread that created it; that thread must pump messages.
pub struct DrawLayer {
    hwnd: HWND,
    width: u32,
    height: u32,
    /// Created on the first [`DrawLayer::present`], then reused.
    surface: Option<Surface>,
    state: Rc<State>,
}

impl std::fmt::Debug for DrawLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DrawLayer")
            .field("hwnd", &self.hwnd)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("interactive", &self.state.interactive.get())
            .finish_non_exhaustive()
    }
}

impl DrawLayer {
    /// Creates the layer over `area` (physical desktop pixels), hidden from screen capture,
    /// fully transparent and click-through. `on_input` is called on this thread.
    ///
    /// `on_input` runs inside the window procedure: it must not drop the layer.
    ///
    /// # Errors
    /// `E_INVALIDARG` for an empty area; otherwise when the window can't be created.
    pub fn create(
        area: Rect,
        on_input: impl Fn(LayerInput) + 'static,
    ) -> windows::core::Result<Self> {
        let (Ok(width), Ok(height)) = (u32::try_from(area.width), u32::try_from(area.height))
        else {
            return Err(E_INVALIDARG.into());
        };
        if width == 0 || height == 0 {
            return Err(E_INVALIDARG.into());
        }
        register_class()?;
        let hwnd = create_window(area)?;
        let state = Rc::new(State {
            on_input: Box::new(on_input),
            interactive: Cell::new(false),
        });
        // SAFETY: the pointer stays valid while it is stored: `state` is owned by the
        // returned layer, and Drop clears the user data before the Rc is released.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::as_ptr(&state) as isize) };
        Ok(Self {
            hwnd,
            width,
            height,
            surface: None,
            state,
        })
    }

    /// Layer size in pixels (the area's size).
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Interactive: the layer catches the mouse (the caller presents a background of alpha 1
    /// so every pixel is hit-testable), shows a crosshair cursor, and takes keyboard focus so
    /// Esc arrives. Not interactive: `WS_EX_TRANSPARENT`, clicks pass through to the apps
    /// below.
    pub fn set_interactive(&mut self, on: bool) {
        if self.state.interactive.replace(on) == on {
            return;
        }
        // SAFETY: `hwnd` is this layer's live window, owned by this thread.
        let style =
            WINDOW_EX_STYLE(unsafe { GetWindowLongW(self.hwnd, GWL_EXSTYLE) }.cast_unsigned());
        let style = if on {
            style & !PASS_THROUGH
        } else {
            style | PASS_THROUGH
        };
        // SAFETY: as above; the style change is applied with SWP_FRAMECHANGED, keeping the
        // window topmost, unmoved and unsized.
        unsafe {
            SetWindowLongW(self.hwnd, GWL_EXSTYLE, style.0.cast_signed());
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED;
            if let Err(e) = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags) {
                tracing::warn!("draw layer: SetWindowPos failed: {e}");
            }
        }
        if on {
            self.take_focus();
        } else {
            // SAFETY: only releases a capture this window holds (a stroke cut short).
            unsafe {
                if GetCapture() == self.hwnd {
                    let _ = ReleaseCapture();
                }
            }
        }
    }

    /// Whether the layer is interactive.
    pub fn is_interactive(&self) -> bool {
        self.state.interactive.get()
    }

    /// Shows `bgra`: premultiplied BGRA, top-down rows, exactly width*height*4 bytes
    /// (anything else is an `E_INVALIDARG` error). Uses `UpdateLayeredWindow` (`ULW_ALPHA`,
    /// `AC_SRC_ALPHA`) with a DIB section created once and reused.
    ///
    /// # Errors
    /// `E_INVALIDARG` for a wrong buffer size; otherwise when GDI or the window update fails.
    pub fn present(&mut self, bgra: &[u8]) -> windows::core::Result<()> {
        let expected = self.width as usize * self.height as usize * 4;
        if bgra.len() != expected {
            return Err(E_INVALIDARG.into());
        }
        let surface = match &mut self.surface {
            Some(surface) => surface,
            slot @ None => slot.insert(Surface::new(self.width, self.height)?),
        };
        // SAFETY: the DIB section holds exactly `expected` bytes (32 bpp, width × height,
        // no row padding at 32 bpp) and does not overlap `bgra`.
        unsafe { std::ptr::copy_nonoverlapping(bgra.as_ptr(), surface.bits, expected) };
        let size = SIZE {
            cx: i32::try_from(self.width).unwrap_or(i32::MAX),
            cy: i32::try_from(self.height).unwrap_or(i32::MAX),
        };
        let source = POINT::default();
        let blend = BLENDFUNCTION {
            BlendOp: u8::try_from(AC_SRC_OVER).unwrap_or(0),
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: u8::try_from(AC_SRC_ALPHA).unwrap_or(1),
        };
        // SAFETY: the window is live; the memory DC has the DIB selected; every pointer
        // refers to a local that outlives the call. No destination point keeps the window
        // where it was created.
        unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                None,
                None,
                Some(&raw const size),
                Some(surface.dc),
                Some(&raw const source),
                COLORREF(0),
                Some(&raw const blend),
                ULW_ALPHA,
            )
        }
    }

    fn take_focus(&self) {
        // SAFETY: `hwnd` is this layer's live window, owned by this thread. Windows may
        // refuse the foreground (another app owns it); keys then don't arrive, which is
        // recoverable, so it is only logged.
        unsafe {
            if !SetForegroundWindow(self.hwnd).as_bool() {
                tracing::warn!(
                    "draw layer: SetForegroundWindow failed: {}",
                    windows::core::Error::from_thread()
                );
            }
            if let Err(e) = SetFocus(Some(self.hwnd)) {
                tracing::warn!("draw layer: SetFocus failed: {e}");
            }
        }
    }
}

impl Drop for DrawLayer {
    fn drop(&mut self) {
        // SAFETY: created by this thread in `create`; the user data is cleared first so the
        // window procedure never sees the state after it is freed, then the window is
        // destroyed once. The surface and state are freed after this body.
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// A 32 bpp top-down DIB section selected into a memory DC.
struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
}

impl Surface {
    fn new(width: u32, height: u32) -> windows::core::Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).unwrap_or(40),
                biWidth: i32::try_from(width).map_err(|_| E_INVALIDARG)?,
                // Negative height: rows run top-down, like the caller's buffer.
                biHeight: -i32::try_from(height).map_err(|_| E_INVALIDARG)?,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: a memory DC compatible with the screen has no preconditions.
        let dc = unsafe { CreateCompatibleDC(None) };
        if dc.is_invalid() {
            return Err(windows::core::Error::from_thread());
        }
        let mut bits = std::ptr::null_mut();
        // SAFETY: `info` describes a valid 32 bpp bitmap; `bits` receives its pixel pointer.
        let bitmap = unsafe {
            CreateDIBSection(
                Some(dc),
                &raw const info,
                DIB_RGB_COLORS,
                &raw mut bits,
                None,
                0,
            )
        };
        let bitmap = match bitmap {
            Ok(bitmap) if !bits.is_null() => bitmap,
            other => {
                // SAFETY: freeing what was created above, once.
                unsafe {
                    if let Ok(bitmap) = other {
                        let _ = DeleteObject(bitmap.into());
                    }
                    let _ = DeleteDC(dc);
                }
                return Err(windows::core::Error::from_thread());
            }
        };
        // SAFETY: both handles are valid and owned here; the old object is restored in Drop.
        let previous = unsafe { SelectObject(dc, bitmap.into()) };
        Ok(Self {
            dc,
            bitmap,
            previous,
            bits: bits.cast(),
        })
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: the bitmap is deselected before both GDI objects are freed, once.
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

fn register_class() -> windows::core::Result<()> {
    // SAFETY: GetModuleHandleW(None) returns this executable's module handle; IDC_ARROW is
    // a system cursor.
    let (instance, arrow) = unsafe { (GetModuleHandleW(None)?, LoadCursorW(None, IDC_ARROW)?) };
    let class = WNDCLASSEXW {
        cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap_or(0),
        lpfnWndProc: Some(window_proc),
        hInstance: instance.into(),
        hCursor: arrow,
        lpszClassName: CLASS_NAME,
        ..Default::default()
    };
    // SAFETY: `class` is fully initialised; the name and procedure are 'static.
    if unsafe { RegisterClassExW(&raw const class) } == 0 {
        // SAFETY: read right after the failing call.
        let error = unsafe { GetLastError() };
        if error.0 != CLASS_ALREADY_EXISTS {
            return Err(error.into());
        }
    }
    Ok(())
}

fn create_window(area: Rect) -> windows::core::Result<HWND> {
    let style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | PASS_THROUGH;
    // SAFETY: the class is registered; the window is destroyed by `DrawLayer::drop` on
    // this thread. A layered window stays invisible until its first UpdateLayeredWindow.
    unsafe {
        let hwnd = CreateWindowExW(
            style,
            CLASS_NAME,
            None,
            WS_POPUP,
            area.x,
            area.y,
            area.width,
            area.height,
            None,
            None,
            Some(GetModuleHandleW(None)?.into()),
            None,
        )?;
        if let Err(e) = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) {
            tracing::warn!("draw layer: SetWindowDisplayAffinity failed: {e}");
        }
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        Ok(hwnd)
    }
}

/// The signed client coordinates packed in a mouse message's `LPARAM` (`GET_X_LPARAM`,
/// `GET_Y_LPARAM`): negative while the mouse is captured outside the window.
#[allow(clippy::cast_possible_truncation)] // truncation to 16 bits is the encoding
fn point(lparam: LPARAM) -> (f32, f32) {
    let bits = lparam.0.cast_unsigned();
    let x = (bits as u16).cast_signed();
    let y = ((bits >> 16) as u16).cast_signed();
    (f32::from(x), f32::from(y))
}

/// Maps a message to layer input, doing the capture bookkeeping it needs.
fn input(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LayerInput> {
    let (x, y) = point(lparam);
    match msg {
        WM_LBUTTONDOWN => {
            // SAFETY: capturing the mouse for this thread's own window during a press.
            unsafe { SetCapture(hwnd) };
            Some(LayerInput::Down { x, y })
        }
        WM_LBUTTONUP => {
            // SAFETY: releases this thread's capture, if any.
            let _ = unsafe { ReleaseCapture() };
            Some(LayerInput::Up { x, y })
        }
        WM_MOUSEMOVE => Some(LayerInput::Move { x, y }),
        WM_KEYDOWN if wparam.0 == usize::from(VK_ESCAPE.0) => Some(LayerInput::Escape),
        _ => None,
    }
}

/// The layer's state, kept alive for the duration of one message even if the callback
/// drops the layer meanwhile.
fn state_of(hwnd: HWND) -> Option<Rc<State>> {
    // SAFETY: user data is 0 or `Rc::as_ptr` of the state owned by the live layer (Drop
    // clears it before releasing that Rc), so the count is ≥ 1 and a new strong reference
    // may be taken.
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State;
        if ptr.is_null() {
            return None;
        }
        Rc::increment_strong_count(ptr);
        Some(Rc::from_raw(ptr))
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(state) = state_of(hwnd).filter(|s| s.interactive.get()) {
        let hit = u32::try_from(lparam.0.cast_unsigned() & 0xFFFF).unwrap_or(0);
        if msg == WM_SETCURSOR && hit == HTCLIENT {
            // SAFETY: IDC_CROSS is a shared system cursor; never freed.
            if let Ok(cross) = unsafe { LoadCursorW(None, IDC_CROSS) } {
                // SAFETY: setting a valid cursor on the thread receiving WM_SETCURSOR.
                unsafe { SetCursor(Some(cross)) };
                return LRESULT(1);
            }
        }
        if let Some(event) = input(hwnd, msg, wparam, lparam) {
            (state.on_input)(event);
            return LRESULT(0);
        }
    }
    // SAFETY: default handling for every other message.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
