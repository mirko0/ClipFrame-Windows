//! Watching the mouse and keyboard while recording (for the cursor track, click and key
//! overlays). Low-level hooks on their own thread see input for every app without
//! changing it; each event is stamped with `QueryPerformanceCounter` time, like the video.
//!
//! The hook callbacks must return quickly (Windows drops slow hooks), so they only hand
//! the event to the callback given to [`InputLog::start`], which should queue it.

use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};

use cf_core::record::keys::KeyDown;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MAPVK_VK_TO_CHAR, MapVirtualKeyW, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU,
    VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, MSG,
    MSLLHOOKSTRUCT, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEMOVE, WM_QUIT, WM_RBUTTONDOWN,
    WM_SYSKEYDOWN,
};

/// Mouse buttons reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    /// Left button.
    Left,
    /// Right button.
    Right,
    /// Middle button.
    Middle,
}

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// The pointer moved to this physical screen position.
    Move {
        /// Horizontal position.
        x: i32,
        /// Vertical position.
        y: i32,
    },
    /// A button went down here.
    Press {
        /// Horizontal position.
        x: i32,
        /// Vertical position.
        y: i32,
        /// Which button.
        button: Button,
    },
    /// A key went down (repeats included).
    Key(KeyDown),
}

/// An input event and when it happened (100 ns units of `QueryPerformanceCounter`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    /// When it happened.
    pub time: i64,
    /// What happened.
    pub input: Input,
}

type Handler = Arc<dyn Fn(Event) + Send + Sync>;

static HANDLER: Mutex<Option<Handler>> = Mutex::new(None);

/// Input is reported while this is alive.
#[derive(Debug)]
pub struct InputLog {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl InputLog {
    /// Starts reporting input to `on_event` (called on the hook thread; keep it short).
    /// `keys`: also watch the keyboard.
    ///
    /// # Errors
    /// When the thread or the hooks can't be set up.
    pub fn start(
        keys: bool,
        on_event: impl Fn(Event) + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        if let Ok(mut handler) = HANDLER.lock() {
            *handler = Some(Arc::new(on_event));
        }
        let (ready_tx, ready_rx) = mpsc::channel();
        let spawned = thread::Builder::new()
            .name("input-log".into())
            .spawn(move || hook_thread(keys, &ready_tx));
        let thread = spawned.inspect_err(|_| clear_handler())?;
        let result = match ready_rx.recv() {
            Ok(Ok(thread_id)) => {
                return Ok(Self {
                    thread_id,
                    thread: Some(thread),
                });
            }
            Ok(Err(err)) => Err(std::io::Error::other(err)),
            Err(_) => Err(std::io::Error::other("the input hook thread ended")),
        };
        let _ = thread.join();
        // Drop the callback so whatever it holds (a channel sender) is released.
        clear_handler();
        result
    }
}

fn clear_handler() {
    if let Ok(mut handler) = HANDLER.lock() {
        *handler = None;
    }
}

impl Drop for InputLog {
    fn drop(&mut self) {
        // SAFETY: posting to a thread id we created; harmless if it has already exited.
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        clear_handler();
    }
}

fn install(
    kind: windows::Win32::UI::WindowsAndMessaging::WINDOWS_HOOK_ID,
) -> windows::core::Result<HHOOK> {
    let callback = if kind == WH_MOUSE_LL {
        mouse_hook
    } else {
        keyboard_hook
    };
    // SAFETY: installs a global low-level hook with a valid callback and this module's
    // handle; it is removed on the same thread before it ends.
    unsafe {
        GetModuleHandleW(None)
            .and_then(|module| SetWindowsHookExW(kind, Some(callback), Some(module.into()), 0))
    }
}

fn hook_thread(keys: bool, ready: &mpsc::Sender<windows::core::Result<u32>>) {
    let hooks = std::iter::once(WH_MOUSE_LL)
        .chain(keys.then_some(WH_KEYBOARD_LL))
        .map(install)
        .collect::<windows::core::Result<Vec<_>>>();
    let hooks = match hooks {
        Ok(hooks) => hooks,
        Err(err) => {
            let _ = ready.send(Err(err));
            return;
        }
    };
    // SAFETY: no preconditions.
    let _ = ready.send(Ok(unsafe { GetCurrentThreadId() }));
    let mut msg = MSG::default();
    // SAFETY: a standard message loop on this thread; it ends with WM_QUIT (or an error).
    unsafe {
        while GetMessageW(&raw mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&raw const msg);
        }
        for hook in hooks {
            let _ = UnhookWindowsHookEx(hook);
        }
    }
}

fn report(input: Input) {
    let handler = HANDLER.lock().ok().and_then(|h| h.clone());
    if let Some(handler) = handler {
        handler(Event {
            time: now_100ns(),
            input,
        });
    }
}

/// `QueryPerformanceCounter` in 100 ns units (the clock the video's frames use).
pub fn now_100ns() -> i64 {
    let (mut count, mut frequency) = (0_i64, 0_i64);
    // SAFETY: valid out-pointers; both calls always succeed on supported Windows.
    unsafe {
        let _ = QueryPerformanceCounter(&raw mut count);
        let _ = QueryPerformanceFrequency(&raw mut frequency);
    }
    i64::try_from(i128::from(count) * 10_000_000 / i128::from(frequency.max(1))).unwrap_or(i64::MAX)
}

unsafe extern "system" fn mouse_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == i32::try_from(HC_ACTION).unwrap_or(0) {
        // SAFETY: for WH_MOUSE_LL with HC_ACTION, lparam points to an MSLLHOOKSTRUCT.
        let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let (x, y) = (info.pt.x, info.pt.y);
        #[allow(clippy::cast_possible_truncation)] // message ids fit in u32
        let input = match wparam.0 as u32 {
            WM_MOUSEMOVE => Some(Input::Move { x, y }),
            WM_LBUTTONDOWN => Some(Input::Press {
                x,
                y,
                button: Button::Left,
            }),
            WM_RBUTTONDOWN => Some(Input::Press {
                x,
                y,
                button: Button::Right,
            }),
            WM_MBUTTONDOWN => Some(Input::Press {
                x,
                y,
                button: Button::Middle,
            }),
            _ => None,
        };
        if let Some(input) = input {
            report(input);
        }
    }
    // SAFETY: passes the event on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    #[allow(clippy::cast_possible_truncation)] // message ids fit in u32
    let message = wparam.0 as u32;
    if code == i32::try_from(HC_ACTION).unwrap_or(0)
        && (message == WM_KEYDOWN || message == WM_SYSKEYDOWN)
    {
        // SAFETY: for WH_KEYBOARD_LL with HC_ACTION, lparam points to a KBDLLHOOKSTRUCT.
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let vk = u16::try_from(info.vkCode).unwrap_or(0);
        report(Input::Key(KeyDown {
            vk,
            ch: char_of(vk),
            ctrl: held(VK_CONTROL),
            alt: held(VK_MENU),
            shift: held(VK_SHIFT),
            win: held(VK_LWIN) || held(VK_RWIN),
        }));
    }
    // SAFETY: passes the event on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn held(key: VIRTUAL_KEY) -> bool {
    // SAFETY: no preconditions; the high bit means "down now".
    unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
}

/// The character `vk` types without modifiers in the current layout (dead keys excluded).
fn char_of(vk: u16) -> Option<char> {
    // SAFETY: a pure lookup in the keyboard layout.
    let code = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_CHAR) };
    if code & 0x8000_0000 != 0 {
        return None; // dead key
    }
    char::from_u32(code & 0xFFFF).filter(|c| !c.is_control())
}
