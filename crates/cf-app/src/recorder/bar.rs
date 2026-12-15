//! The recording bar: a small floating panel with the recording time and the pause, stop
//! and cancel buttons (plus audio toggles). It is kept out of the recording itself.
//!
//! Layout uses fixed sizes, so hit-testing needs no canvas. Coordinates are the window's
//! physical pixels; `s` is the monitor's UI scale.

use std::time::Duration;

use cf_render::{Canvas, Color, RectF, Stroke};

use crate::skin::Palette;

const HEIGHT: f32 = 44.0;
const PAD: f32 = 6.0;
const BUTTON: f32 = 32.0;
const GAP: f32 = 2.0;
const LABEL: f32 = 92.0;
/// Space between groups of buttons.
const GROUP: f32 = 8.0;

/// The red of the recording dot and the stop button.
pub const RED: Color = Color::rgba8(0xE5, 0x48, 0x4D, 0xFF);
const AMBER: Color = Color::rgba8(0xF5, 0xA5, 0x24, 0xFF);

/// A clickable part of the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    /// Record the microphone (on/off).
    Mic,
    /// Record system sound (on/off).
    System,
    /// Draw on screen (on/off).
    Draw,
    /// Show or hide the webcam bubble.
    Webcam,
    Pause,
    Stop,
    Cancel,
}

/// What the bar shows.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // independent on/off states
pub struct BarState {
    /// Seconds left in the countdown; `None` once recording.
    pub countdown: Option<u32>,
    pub elapsed: Duration,
    pub paused: bool,
    /// Microphone and system sound toggles (shown when audio can be recorded).
    pub mic: bool,
    pub system: bool,
    pub audio: bool,
    /// Draw mode is on.
    pub drawing: bool,
    /// The webcam records: whether its bubble shows.
    pub webcam: Option<bool>,
    pub hover: Option<Button>,
}

/// Which optional buttons the bar has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Features {
    pub audio: bool,
    pub webcam: bool,
}

impl BarState {
    pub const fn features(&self) -> Features {
        Features {
            audio: self.audio,
            webcam: self.webcam.is_some(),
        }
    }
}

fn buttons(features: Features) -> Vec<(Button, bool)> {
    // (button, starts a group)
    let mut list = Vec::new();
    if features.audio {
        list.push((Button::Mic, true));
        list.push((Button::System, false));
    }
    list.push((Button::Draw, true));
    if features.webcam {
        list.push((Button::Webcam, false));
    }
    list.push((Button::Pause, true));
    list.push((Button::Stop, false));
    list.push((Button::Cancel, false));
    list
}

/// The bar's size in pixels.
pub fn size(features: Features, s: f32) -> (u32, u32) {
    let (width, _) = layout_buttons(features, s);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // small positive sizes
    (width.ceil() as u32, (HEIGHT * s).ceil() as u32)
}

fn layout_buttons(features: Features, s: f32) -> (f32, Vec<(Button, RectF)>) {
    let mut x = PAD + LABEL;
    let top = (HEIGHT - BUTTON) / 2.0;
    let rects = buttons(features)
        .into_iter()
        .map(|(button, group)| {
            x += if group { GROUP } else { GAP };
            let rect = RectF::new(x * s, top * s, BUTTON * s, BUTTON * s);
            x += BUTTON;
            (button, rect)
        })
        .collect();
    ((x + PAD) * s, rects)
}

/// The button under `p`.
pub fn hit(features: Features, s: f32, (x, y): (f32, f32)) -> Option<Button> {
    layout_buttons(features, s)
        .1
        .into_iter()
        .find(|(_, r)| x >= r.x && x < r.right() && y >= r.y && y < r.bottom())
        .map(|(button, _)| button)
}

/// `m:ss`, or `h:mm:ss` past an hour.
pub fn format_time(elapsed: Duration) -> String {
    let total = elapsed.as_secs();
    let (h, m, sec) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{sec:02}")
    } else {
        format!("{m}:{sec:02}")
    }
}

/// One painting pass: the canvas with the colours and scale it uses.
struct Painter<'a, 'c> {
    canvas: &'a Canvas<'c>,
    palette: &'a Palette,
    s: f32,
}

/// Draws the whole bar.
pub fn paint(canvas: &Canvas<'_>, state: &BarState, palette: &Palette, s: f32) {
    let (w, h) = canvas.size();
    canvas.clear(palette.surface);
    canvas.stroke_outside(RectF::new(0.0, 0.0, w, h).inflate(-1.0), 1.0, palette.line);
    let painter = Painter { canvas, palette, s };
    painter.label(state);
    for (button, rect) in layout_buttons(state.features(), s).1 {
        if state.countdown.is_some()
            && matches!(button, Button::Pause | Button::Stop | Button::Draw)
        {
            continue;
        }
        if state.drawing && button == Button::Draw {
            canvas.fill_rounded(rect, 6.0 * s, palette.soft);
        } else if state.hover == Some(button) {
            canvas.fill_rounded(rect, 6.0 * s, palette.hover);
        }
        painter.button(button, rect, state);
    }
}

impl Painter<'_, '_> {
    fn label(&self, state: &BarState) {
        let s = self.s;
        let mid = HEIGHT * s / 2.0;
        let text = match state.countdown {
            Some(n) => format!("Recording in {n}"),
            None => format_time(state.elapsed),
        };
        let mut x = (PAD + 8.0) * s;
        if state.countdown.is_none() {
            let r = 5.0 * s;
            let dot = RectF::new(x, mid - r, 2.0 * r, 2.0 * r);
            self.canvas
                .fill_ellipse(dot, if state.paused { AMBER } else { RED });
            x += 2.0 * r + 8.0 * s;
        }
        if let Some(block) = self.canvas.text_sized(&text, 14.0 * s, true) {
            let color = if state.paused {
                self.palette.muted
            } else {
                self.palette.ink
            };
            self.canvas
                .draw_text(&block, x, mid - block.height / 2.0, color);
        }
    }

    fn button(&self, button: Button, rect: RectF, state: &BarState) {
        let (canvas, s) = (self.canvas, self.s);
        let c = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        let ink = self.palette.ink;
        match button {
            Button::Pause if state.paused => {
                let r = 7.0 * s;
                canvas.fill_polygon(
                    &[
                        (c.0 - r * 0.6, c.1 - r),
                        (c.0 + r, c.1),
                        (c.0 - r * 0.6, c.1 + r),
                    ],
                    ink,
                );
            }
            Button::Pause => {
                for dx in [-4.0, 2.0] {
                    canvas.fill_rounded(
                        RectF::new(c.0 + dx * s, c.1 - 7.0 * s, 3.0 * s, 14.0 * s),
                        s,
                        ink,
                    );
                }
            }
            Button::Stop => {
                canvas.fill_rounded(
                    RectF::new(c.0 - 6.0 * s, c.1 - 6.0 * s, 12.0 * s, 12.0 * s),
                    2.0 * s,
                    RED,
                );
            }
            Button::Cancel => {
                let r = 5.5 * s;
                self.line((c.0 - r, c.1 - r), (c.0 + r, c.1 + r), self.palette.muted);
                self.line((c.0 - r, c.1 + r), (c.0 + r, c.1 - r), self.palette.muted);
            }
            Button::Mic | Button::System | Button::Draw | Button::Webcam => {
                self.toggle(button, c, state);
            }
        }
        let off = (button == Button::Mic && !state.mic)
            || (button == Button::System && !state.system)
            || (button == Button::Webcam && state.webcam == Some(false));
        if off {
            let r = 8.0 * s;
            self.line((c.0 - r, c.1 + r), (c.0 + r, c.1 - r), RED);
        }
    }

    /// The glyph of a button that turns something on or off.
    fn toggle(&self, button: Button, c: (f32, f32), state: &BarState) {
        let (canvas, s, palette) = (self.canvas, self.s, self.palette);
        match button {
            Button::Mic => super::glyphs::mic(canvas, c, s, toggle_ink(state.mic, palette)),
            Button::System => {
                super::glyphs::speaker(canvas, c, s, toggle_ink(state.system, palette));
            }
            Button::Draw => {
                let ink = if state.drawing {
                    palette.soft_ink
                } else {
                    palette.ink
                };
                super::glyphs::pen(canvas, c, s, ink);
            }
            Button::Webcam => {
                let shown = state.webcam.unwrap_or(false);
                super::glyphs::camera(canvas, c, s, toggle_ink(shown, palette));
            }
            Button::Pause | Button::Stop | Button::Cancel => {}
        }
    }

    fn line(&self, from: (f32, f32), to: (f32, f32), color: Color) {
        let stroke = Stroke {
            width: 2.0 * self.s,
            color,
            dash: cf_render::LineDash::Solid,
        };
        self.canvas.stroke_line(from, to, &stroke);
    }
}

fn toggle_ink(on: bool, palette: &Palette) -> Color {
    if on { palette.ink } else { palette.muted }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_naturally() {
        assert_eq!(format_time(Duration::from_secs(0)), "0:00");
        assert_eq!(format_time(Duration::from_secs(75)), "1:15");
        assert_eq!(format_time(Duration::from_secs(3 * 3600 + 5)), "3:00:05");
    }

    #[test]
    fn buttons_are_hit_where_they_are_drawn() {
        let all = Features {
            audio: true,
            webcam: true,
        };
        let (_, rects) = layout_buttons(all, 1.5);
        assert_eq!(rects.len(), 7);
        for (button, rect) in rects {
            let centre = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
            assert_eq!(hit(all, 1.5, centre), Some(button));
        }
        assert_eq!(hit(all, 1.5, (2.0, 2.0)), None);
    }

    #[test]
    fn optional_buttons_widen_the_bar() {
        let none = Features {
            audio: false,
            webcam: false,
        };
        let audio = Features {
            audio: true,
            ..none
        };
        let webcam = Features {
            webcam: true,
            ..none
        };
        assert!(size(audio, 1.0).0 > size(none, 1.0).0);
        assert!(size(webcam, 1.0).0 > size(none, 1.0).0);
    }
}

#[cfg(test)]
mod preview {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn preview_states() -> [(&'static str, BarState); 3] {
        let base = BarState {
            countdown: None,
            elapsed: Duration::from_secs(83),
            paused: false,
            mic: true,
            system: true,
            audio: true,
            drawing: false,
            webcam: Some(true),
            hover: None,
        };
        [
            (
                "countdown",
                BarState {
                    countdown: Some(3),
                    elapsed: Duration::ZERO,
                    ..base.clone()
                },
            ),
            (
                "recording",
                BarState {
                    mic: false,
                    drawing: true,
                    webcam: Some(false),
                    hover: Some(Button::Stop),
                    ..base.clone()
                },
            ),
            (
                "paused",
                BarState {
                    elapsed: Duration::from_secs(3725),
                    paused: true,
                    system: false,
                    ..base
                },
            ),
        ]
    }

    /// Renders the bar in both looks and states to PNGs in `CF_BAR_PREVIEW` (a folder).
    #[test]
    #[ignore = "needs a GPU; writes preview images"]
    fn render_previews() {
        let Ok(dir) = std::env::var("CF_BAR_PREVIEW") else {
            return;
        };
        let gpu = cf_render::Gpu::new().unwrap();
        let s = 1.5;
        for look in cf_core::config::Look::ALL {
            let palette = Palette::of(look);
            let states = preview_states();
            for (name, state) in states {
                let png = render(&gpu, &state, &palette, s);
                std::fs::write(format!("{dir}/bar-{look:?}-{name}.png"), png).unwrap();
            }
        }
    }

    fn render(gpu: &cf_render::Gpu, state: &BarState, palette: &Palette, s: f32) -> Vec<u8> {
        let size = size(state.features(), s);
        let image =
            cf_render::render_to_image(gpu, size, |canvas| paint(canvas, state, palette, s))
                .unwrap();
        cf_core::encode::png(&image).unwrap()
    }
}
