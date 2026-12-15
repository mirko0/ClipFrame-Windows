//! Turning the mouse and keyboard events seen while recording into the timeline's cursor,
//! click and key lists: desktop positions become video positions, pointer movement is
//! thinned to about 60 samples a second, and keys follow the privacy rules of [`keys`].
//!
//! [`keys`]: super::keys

use super::keys::{self, KeyDown, KeysMode};
use super::timeline::{Click, CursorSample, KeyPress, MouseButton, Timeline};

/// Shortest time between two logged pointer positions (about 60 Hz).
pub const CURSOR_INTERVAL_MS: u64 = 16;

/// Collects input for one recording. Times are milliseconds of the recording.
#[derive(Debug, Clone)]
pub struct Collector {
    /// The recorded area's top-left on the desktop.
    origin: (i32, i32),
    keys: KeysMode,
    cursor: Vec<CursorSample>,
    /// The newest position, held back while it came too soon after the last sample.
    pending: Option<CursorSample>,
    clicks: Vec<Click>,
    pressed: Vec<KeyPress>,
}

impl Collector {
    /// A collector for an area whose top-left is at `origin` on the desktop.
    pub const fn new(origin: (i32, i32), keys: KeysMode) -> Self {
        Self {
            origin,
            keys,
            cursor: Vec::new(),
            pending: None,
            clicks: Vec::new(),
            pressed: Vec::new(),
        }
    }

    fn local(&self, x: i32, y: i32) -> (i32, i32) {
        (x - self.origin.0, y - self.origin.1)
    }

    /// The pointer moved to desktop position `(x, y)` at `t`.
    pub fn pointer(&mut self, t: u64, x: i32, y: i32) {
        let (x, y) = self.local(x, y);
        let sample = CursorSample { t, x, y };
        match self.cursor.last() {
            Some(last) if t < last.t + CURSOR_INTERVAL_MS => self.pending = Some(sample),
            _ => {
                // A held-back position that was then kept a while is where the pointer
                // rested: log it; otherwise the new position supersedes it.
                if self.pending.is_some_and(|p| t >= p.t + CURSOR_INTERVAL_MS) {
                    self.flush_pending();
                }
                self.pending = None;
                self.push_cursor(sample);
            }
        }
    }

    fn flush_pending(&mut self) {
        if let Some(pending) = self.pending.take() {
            self.push_cursor(pending);
        }
    }

    fn push_cursor(&mut self, sample: CursorSample) {
        let moved = self
            .cursor
            .last()
            .is_none_or(|last| (last.x, last.y) != (sample.x, sample.y));
        if moved && self.cursor.last().is_none_or(|last| sample.t >= last.t) {
            self.cursor.push(sample);
        }
    }

    /// `button` went down at desktop position `(x, y)` at `t` (the pointer is logged there
    /// too, so zooms find it).
    pub fn click(&mut self, t: u64, x: i32, y: i32, button: MouseButton) {
        self.flush_pending();
        let (lx, ly) = self.local(x, y);
        self.push_cursor(CursorSample { t, x: lx, y: ly });
        self.clicks.push(Click {
            t,
            x: lx,
            y: ly,
            button,
        });
    }

    /// A key went down at `t`; `in_password` when a password field has the focus.
    pub fn key(&mut self, t: u64, key: KeyDown, in_password: bool) {
        if let Some(label) = keys::label(key, self.keys, in_password) {
            self.pressed.push(KeyPress { t, label });
        }
    }

    /// Whether key presses are wanted at all.
    pub fn wants_keys(&self) -> bool {
        self.keys != KeysMode::Off
    }

    /// Puts what was collected into `timeline`.
    pub fn finish_into(mut self, timeline: &mut Timeline) {
        self.flush_pending();
        timeline.cursor = self.cursor;
        timeline.clicks = self.clicks;
        timeline.keys_pressed = self.pressed;
        timeline.keys = self.keys;
    }
}

/// Converts a position in 100 ns ticks to milliseconds.
pub fn ticks_to_ms(ticks: i64) -> u64 {
    u64::try_from(ticks / 10_000).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finished(collector: Collector) -> Timeline {
        let mut timeline = Timeline::default();
        collector.finish_into(&mut timeline);
        timeline
    }

    #[test]
    fn positions_are_relative_to_the_area() {
        let mut c = Collector::new((100, 50), KeysMode::Shortcuts);
        c.pointer(0, 110, 70);
        c.click(40, 150, 60, MouseButton::Right);
        let t = finished(c);
        assert_eq!((t.cursor[0].x, t.cursor[0].y), (10, 20));
        assert_eq!(t.clicks[0].x, 50);
        assert_eq!(t.clicks[0].button, MouseButton::Right);
        assert_eq!(t.cursor_at(40), Some((50, 10)));
    }

    #[test]
    fn movement_is_thinned_but_the_resting_place_is_kept() {
        let mut c = Collector::new((0, 0), KeysMode::Off);
        for i in 0..10_u64 {
            let x = i32::try_from(i).unwrap_or(0);
            c.pointer(i * 2, x, 0); // every 2 ms
        }
        let t = finished(c);
        assert_eq!(t.cursor.first().map(|s| s.x), Some(0));
        assert_eq!(t.cursor.last().map(|s| (s.t, s.x)), Some((18, 9)));
        assert!(t.cursor.len() <= 3, "{:?}", t.cursor);
    }

    #[test]
    fn a_resting_place_before_a_jump_is_kept() {
        let mut c = Collector::new((0, 0), KeysMode::Off);
        c.pointer(0, 0, 0);
        c.pointer(10, 50, 0); // held back
        c.pointer(5_000, 90, 0);
        let t = finished(c);
        assert_eq!(t.cursor_at(4_000), Some((50, 0)));
    }

    #[test]
    fn standing_still_logs_nothing_new() {
        let mut c = Collector::new((0, 0), KeysMode::Off);
        c.pointer(0, 5, 5);
        c.pointer(100, 5, 5);
        c.pointer(200, 6, 5);
        assert_eq!(finished(c).cursor.len(), 2);
    }

    #[test]
    fn keys_follow_the_privacy_mode() {
        let typed = KeyDown {
            vk: 0x41,
            ch: Some('a'),
            ..KeyDown::default()
        };
        let save = KeyDown {
            ctrl: true,
            vk: 0x53,
            ch: Some('s'),
            ..KeyDown::default()
        };
        let mut c = Collector::new((0, 0), KeysMode::Shortcuts);
        c.key(1, typed, false);
        c.key(2, save, false);
        let t = finished(c);
        assert_eq!(t.keys_pressed.len(), 1);
        assert_eq!(t.keys_pressed[0].label, "Ctrl+S");
        assert_eq!(t.keys, KeysMode::Shortcuts);
        assert!(!Collector::new((0, 0), KeysMode::Off).wants_keys());
    }

    #[test]
    fn ticks_become_milliseconds() {
        assert_eq!(ticks_to_ms(25_000), 2);
        assert_eq!(ticks_to_ms(-5), 0);
    }
}
