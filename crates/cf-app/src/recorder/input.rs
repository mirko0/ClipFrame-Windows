//! The input thread: low-level mouse and keyboard hooks report every event (on their own
//! thread, which must answer Windows quickly); this thread places them on the recording
//! clock and logs them for `timeline.json`. Whether a password field has the focus is
//! asked through UI Automation here, never on the hook thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;

use cf_core::record::collect::{Collector, ticks_to_ms};
use cf_core::record::keys::KeysMode;
use cf_core::record::timeline::{MouseButton, Timeline};
use cf_platform::input_log::{Button, Event, Input, InputLog};
use cf_platform::ui_automation::UiAutomation;

use super::engine::Control;

/// Logs input while alive; [`InputRecorder::finish`] hands over what was logged.
pub struct InputRecorder {
    log: Option<InputLog>,
    thread: Option<JoinHandle<Collector>>,
}

/// Starts logging input for an area whose top-left is `origin`. `drawing` is set while the
/// user draws on screen (those clicks aren't clicks in the app). `None` when the hooks
/// can't be installed (recording goes on without these layers).
pub fn start(
    origin: (i32, i32),
    keys: KeysMode,
    control: Arc<Control>,
    drawing: Arc<AtomicBool>,
) -> Option<InputRecorder> {
    let (tx, rx) = mpsc::channel::<Event>();
    let thread = std::thread::Builder::new()
        .name("recorder-input".into())
        .spawn(move || collect(&rx, Collector::new(origin, keys), &control, &drawing))
        .inspect_err(|err| tracing::warn!("no input thread: {err}"))
        .ok()?;
    let log = InputLog::start(keys != KeysMode::Off, move |event| {
        let _ = tx.send(event);
    });
    match log {
        Ok(log) => Some(InputRecorder {
            log: Some(log),
            thread: Some(thread),
        }),
        Err(err) => {
            tracing::warn!("no clicks or keys in this recording: {err}");
            // `InputLog::start` dropped the callback and its sender on failure, so the
            // thread ends by itself.
            let _ = thread.join();
            None
        }
    }
}

impl InputRecorder {
    /// Stops the hooks and puts the cursor, clicks and keys into `timeline`.
    pub fn finish(mut self, timeline: &mut Timeline) {
        drop(self.log.take()); // drops the hook callback, closing the channel
        if let Some(thread) = self.thread.take() {
            if let Ok(collector) = thread.join() {
                collector.finish_into(timeline);
            } else {
                tracing::error!("the input thread panicked");
            }
        }
    }
}

impl Drop for InputRecorder {
    fn drop(&mut self) {
        drop(self.log.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn collect(
    rx: &mpsc::Receiver<Event>,
    mut collector: Collector,
    control: &Control,
    drawing: &AtomicBool,
) -> Collector {
    let ui = if collector.wants_keys() {
        UiAutomation::new()
            .inspect_err(|err| tracing::warn!("password fields can't be detected: {err}"))
            .ok()
    } else {
        None
    };
    while let Ok(event) = rx.recv() {
        let Some(position) = control.position(event.time) else {
            continue; // before the countdown ended, or paused
        };
        let t = ticks_to_ms(position);
        match event.input {
            Input::Move { x, y } => collector.pointer(t, x, y),
            Input::Press { x, y, button } => {
                if drawing.load(Ordering::Relaxed) {
                    collector.pointer(t, x, y);
                } else {
                    collector.click(t, x, y, button_of(button));
                }
            }
            Input::Key(key) => {
                // Unknown counts as a password: never show what might be one.
                let secret = ui
                    .as_ref()
                    .is_none_or(|ui| ui.focus_is_password().unwrap_or(true));
                collector.key(t, key, secret);
            }
        }
    }
    collector
}

const fn button_of(button: Button) -> MouseButton {
    match button {
        Button::Left => MouseButton::Left,
        Button::Right => MouseButton::Right,
        Button::Middle => MouseButton::Middle,
    }
}
