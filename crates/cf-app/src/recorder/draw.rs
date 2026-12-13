//! Drawing on screen while recording: a layered window over the recorded area, kept out
//! of the recording. While drawing it catches the mouse (an almost invisible background);
//! otherwise clicks pass through, and strokes stay visible until they fade. The strokes go
//! to `timeline.json`, so the editor draws them into the video (and they stay editable).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use cf_core::geometry::Rect;
use cf_core::record::ink::{Ink, Pen};
use cf_core::record::timeline::{Stroke, StrokePoint};
use cf_platform::draw_layer::{DrawLayer, LayerInput};

/// Pen colour (`0xRRGGBB`).
const PEN: u32 = 0x00E5_484D;
/// Pen width in video pixels.
const PEN_WIDTH: f32 = 5.0;
/// The pen for live drawing.
const PEN_NOW: Pen = Pen {
    width: PEN_WIDTH,
    rgb: PEN,
    opacity: 1.0,
};
/// How long a stroke takes to fade out (matches the timeline's fade).
const FADE_OUT_MS: u64 = 400;
/// Redraw interval while a stroke fades.
const FADE_STEP: Duration = Duration::from_millis(33);
/// A stroke is redrawn until this long after its fade starts (one step past the fade,
/// so its last trace is cleared).
const FADE_WINDOW_MS: u64 = FADE_OUT_MS + 33;

/// The drawing layer and the strokes made on it.
pub struct Drawing {
    layer: DrawLayer,
    queue: Rc<RefCell<Vec<LayerInput>>>,
    ink: Ink,
    strokes: Vec<Stroke>,
    current: Option<Stroke>,
    /// Drawings fade this long after they were drawn (0: they stay).
    fade_ms: u64,
    /// Shared with the input thread: clicks while drawing aren't app clicks.
    on: Arc<AtomicBool>,
}

impl Drawing {
    /// Creates the (invisible, click-through) layer over `area`. `wake` is called when input
    /// arrives; the caller then calls [`Drawing::process`].
    pub fn open(
        area: Rect,
        fade_ms: u64,
        on: Arc<AtomicBool>,
        wake: impl Fn() + 'static,
    ) -> Option<Self> {
        let queue = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&queue);
        let layer = DrawLayer::create(area, move |input| {
            sink.borrow_mut().push(input);
            wake();
        })
        .inspect_err(|err| tracing::warn!("no drawing layer: {err}"))
        .ok()?;
        let (w, h) = layer.size();
        Some(Self {
            layer,
            queue,
            ink: Ink::new(w, h),
            strokes: Vec::new(),
            current: None,
            fade_ms,
            on,
        })
    }

    /// Whether draw mode is on.
    pub fn is_on(&self) -> bool {
        self.layer.is_interactive()
    }

    /// Turns draw mode on or off at recording time `now` (ms).
    pub fn set_on(&mut self, on: bool, now: u64) {
        if !on {
            self.end_stroke();
        }
        self.layer.set_interactive(on);
        self.on.store(on, Ordering::Relaxed);
        self.render(now);
        tracing::info!(on, "draw mode");
    }

    /// Handles queued input at recording time `now`; returns `true` when Esc asked to leave
    /// draw mode.
    pub fn process(&mut self, now: u64) -> bool {
        let inputs: Vec<LayerInput> = self.queue.borrow_mut().drain(..).collect();
        let mut escape = false;
        for input in inputs {
            match input {
                LayerInput::Down { x, y } => {
                    self.end_stroke();
                    self.current = Some(Stroke {
                        color: PEN,
                        width: PEN_WIDTH,
                        points: vec![StrokePoint { t: now, x, y }],
                    });
                    self.ink.segment((x, y), (x, y), PEN_NOW);
                }
                LayerInput::Move { x, y } => self.extend(now, x, y),
                LayerInput::Up { x, y } => {
                    self.extend(now, x, y);
                    self.end_stroke();
                }
                LayerInput::Escape => escape = true,
            }
        }
        self.present();
        escape
    }

    fn extend(&mut self, now: u64, x: f32, y: f32) {
        let Some(stroke) = self.current.as_mut() else {
            return;
        };
        if let Some(last) = stroke.points.last() {
            self.ink.segment((last.x, last.y), (x, y), PEN_NOW);
        }
        stroke.points.push(StrokePoint { t: now, x, y });
    }

    fn end_stroke(&mut self) {
        if let Some(stroke) = self.current.take() {
            self.strokes.push(stroke);
        }
    }

    /// Redraws every stroke as it looks at `now` (fading ones fainter).
    pub fn render(&mut self, now: u64) {
        self.ink.clear(u8::from(self.is_on()));
        for stroke in self.strokes.iter().chain(self.current.as_ref()) {
            let opacity = stroke.opacity_at(now, self.fade_ms);
            if opacity > 0.0 {
                let points: Vec<(f32, f32)> = stroke.points.iter().map(|p| (p.x, p.y)).collect();
                self.ink.stroke(
                    &points,
                    Pen {
                        width: stroke.width,
                        rgb: stroke.color,
                        opacity,
                    },
                );
            }
        }
        self.present();
    }

    fn present(&mut self) {
        if let Err(err) = self.layer.present(self.ink.pixels()) {
            tracing::warn!("could not show the drawing: {err}");
        }
    }

    /// When the layer next needs redrawing for fades, given recording time `now`.
    pub fn next_redraw(&self, now: u64) -> Option<Instant> {
        if self.fade_ms == 0 {
            return None;
        }
        let next = self
            .strokes
            .iter()
            .map(|s| s.end() + self.fade_ms)
            .filter(|fade_at| now < fade_at + FADE_WINDOW_MS)
            .min()?;
        Some(if next <= now {
            Instant::now() + FADE_STEP
        } else {
            Instant::now() + Duration::from_millis(next - now)
        })
    }

    /// Whether a stroke is fading at recording time `now`, so the layer needs a redraw.
    pub fn is_fading(&self, now: u64) -> bool {
        self.fade_ms != 0
            && self.strokes.iter().any(|s| {
                let fade_at = s.end() + self.fade_ms;
                (fade_at..fade_at + FADE_WINDOW_MS).contains(&now)
            })
    }

    /// The strokes drawn, for `timeline.json`.
    pub fn finish(mut self) -> Vec<Stroke> {
        self.end_stroke();
        self.on.store(false, Ordering::Relaxed);
        std::mem::take(&mut self.strokes)
    }
}
