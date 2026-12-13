//! Windows platform services for ClipFrame.
//!
//! Every `unsafe` Win32/WinRT call in the project lives in this crate, wrapped in a safe
//! function with Rust types. Each `unsafe` block carries a `// SAFETY:` comment.

#![warn(missing_docs)]

pub mod paths;
pub mod shell;

#[cfg(windows)]
pub mod animation;
#[cfg(windows)]
pub mod audio;
#[cfg(windows)]
pub mod audio_out;
#[cfg(windows)]
pub mod clipboard;
#[cfg(windows)]
pub mod color_dialog;
#[cfg(windows)]
mod com;
#[cfg(windows)]
pub mod cursor;
#[cfg(windows)]
pub mod drag;
#[cfg(windows)]
pub mod draw_layer;
#[cfg(windows)]
pub mod focus;
#[cfg(windows)]
pub mod folder_picker;
#[cfg(windows)]
pub mod foreground;
#[cfg(windows)]
pub mod input_log;
#[cfg(windows)]
pub mod ipc;
#[cfg(windows)]
pub mod keyboard;
#[cfg(windows)]
pub mod monitors;
#[cfg(windows)]
pub mod ocr;
#[cfg(windows)]
pub mod record_frame;
#[cfg(windows)]
pub mod screen_capture;
#[cfg(windows)]
pub mod single_instance;
#[cfg(windows)]
pub mod snipping;
#[cfg(windows)]
pub mod startup;
#[cfg(windows)]
pub mod time;
#[cfg(windows)]
pub mod toast;
#[cfg(windows)]
pub mod ui_automation;
#[cfg(windows)]
pub mod window_list;
#[cfg(windows)]
pub mod window_shape;
