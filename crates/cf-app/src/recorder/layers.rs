//! Everything recorded beside the screen and sound: clicks and keys (input hooks), drawings
//! (the draw layer) and the webcam (camera thread and bubble). Started with the recording,
//! finished into `timeline.json`.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

use cf_core::config::OverlayConfig;
use cf_core::geometry::Rect;
use cf_core::record::timeline::Timeline;
use cf_render::Gpu;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

use super::draw::Drawing;
use super::engine::Control;
use super::input::{self, InputRecorder};
use super::webcam::{self, Bubble, Latest, WebcamJob};

/// What the layers need to start.
pub struct LayerSetup<'a> {
    /// The recorded area (physical desktop pixels).
    pub area: Rect,
    pub overlays: &'a OverlayConfig,
    /// The project folder (`webcam.mp4` goes there).
    pub project: &'a std::path::Path,
    /// Wakes the event loop for draw input.
    pub wake_draw: Box<dyn Fn()>,
    /// Wakes the event loop for a new webcam frame (from the camera thread).
    pub wake_webcam: Box<dyn Fn() + Send>,
}

/// The running layers.
#[derive(Default)]
pub struct Layers {
    input: Option<InputRecorder>,
    drawing: Option<Drawing>,
    bubble: Option<Bubble>,
    camera: Option<JoinHandle<anyhow::Result<bool>>>,
    latest: Arc<Mutex<Latest>>,
}

impl Layers {
    /// Starts every layer the settings ask for; a layer that fails is left out (logged).
    pub fn start(
        event_loop: &ActiveEventLoop,
        gpu: &Gpu,
        setup: LayerSetup<'_>,
        control: &Arc<Control>,
    ) -> Self {
        let mut layers = Self::default();
        let drawing_flag = Arc::new(AtomicBool::new(false));
        let origin = (setup.area.x, setup.area.y);
        layers.input = input::start(
            origin,
            setup.overlays.keys,
            Arc::clone(control),
            Arc::clone(&drawing_flag),
        );
        let fade = setup.overlays.drawing_fade_ms();
        layers.drawing = Drawing::open(setup.area, fade, drawing_flag, setup.wake_draw);
        if setup.overlays.webcam {
            let job = WebcamJob {
                camera: setup.overlays.camera.clone(),
                file: setup.project.join("webcam.mp4"),
                control: Arc::clone(control),
                latest: Arc::clone(&layers.latest),
                notify: setup.wake_webcam,
            };
            layers.start_webcam(event_loop, gpu, job, setup.area);
        }
        layers
    }

    fn start_webcam(
        &mut self,
        event_loop: &ActiveEventLoop,
        gpu: &Gpu,
        job: WebcamJob,
        area: Rect,
    ) {
        match webcam::spawn(job) {
            Ok(thread) => self.camera = Some(thread),
            Err(err) => {
                tracing::warn!("no webcam thread: {err}");
                return;
            }
        }
        self.bubble = Bubble::open(event_loop, gpu, area)
            .inspect_err(|err| tracing::warn!("no webcam bubble: {err:#}"))
            .ok();
    }

    /// Whether draw mode is on.
    pub fn is_drawing(&self) -> bool {
        self.drawing.as_ref().is_some_and(Drawing::is_on)
    }

    /// The webcam records: whether its bubble shows.
    pub fn webcam_shown(&self) -> Option<bool> {
        self.bubble.as_ref().map(Bubble::is_shown)
    }

    /// Turns draw mode on or off at recording time `now`.
    pub fn toggle_draw(&mut self, now: u64) {
        if let Some(drawing) = self.drawing.as_mut() {
            let on = !drawing.is_on();
            drawing.set_on(on, now);
        }
    }

    /// Draw input arrived; returns whether draw mode changed (Esc).
    pub fn on_draw_input(&mut self, now: u64) -> bool {
        let Some(drawing) = self.drawing.as_mut() else {
            return false;
        };
        let leave = drawing.process(now);
        if leave {
            drawing.set_on(false, now);
        }
        leave
    }

    /// Redraws fading drawings.
    pub fn on_timer(&mut self, now: u64) {
        if let Some(drawing) = self.drawing.as_mut()
            && drawing
                .next_redraw(now)
                .is_some_and(|at| at <= Instant::now())
        {
            drawing.render(now);
        }
    }

    /// When fading drawings next need redrawing.
    pub fn next_redraw(&self, now: u64) -> Option<Instant> {
        self.drawing.as_ref()?.next_redraw(now)
    }

    /// Shows or hides the webcam bubble.
    pub fn toggle_webcam(&mut self, now: u64) {
        if let Some(bubble) = self.bubble.as_mut() {
            let shown = !bubble.is_shown();
            bubble.set_shown(shown, now);
        }
    }

    /// A new camera frame is ready for the bubble.
    pub fn on_webcam_frame(&mut self, gpu: &Gpu) {
        if let Some(bubble) = self.bubble.as_mut() {
            bubble.take_frame(gpu, &self.latest);
        }
    }

    /// Handles an event of the bubble window; `false` when it isn't the bubble's.
    pub fn bubble_event(&mut self, id: WindowId, event: &WindowEvent, now: u64, gpu: &Gpu) -> bool {
        let Some(bubble) = self.bubble.as_mut().filter(|b| b.window.id() == id) else {
            return false;
        };
        match event {
            WindowEvent::RedrawRequested => bubble.paint(gpu),
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let _ = bubble.window.drag_window();
            }
            WindowEvent::Moved(at) => bubble.moved(now, *at),
            _ => {}
        }
        true
    }

    /// Ends every layer (call after the recording stopped) and puts what they logged into
    /// `timeline`; `end` is the recording's length in ms.
    pub fn finish(mut self, timeline: &mut Timeline, end: u64) {
        if let Some(input) = self.input.take() {
            input.finish(timeline);
        }
        if let Some(drawing) = self.drawing.take() {
            timeline.strokes = drawing.finish();
        }
        let recorded = self
            .camera
            .take()
            .is_some_and(|thread| match thread.join() {
                Ok(Ok(wrote)) => wrote,
                Ok(Err(_)) => false,
                Err(_) => {
                    tracing::error!("the webcam thread panicked");
                    false
                }
            });
        if let Some(bubble) = self.bubble.take() {
            let log = bubble.finish(end);
            timeline.webcam = recorded.then_some(log);
        }
    }
}
