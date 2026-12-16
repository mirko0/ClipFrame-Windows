//! Capture orchestration inside the helper process: delay → freeze → overlay → crop → deliver.
//!
//! The GPU device lives as long as this controller, i.e. as long as the helper process. When
//! the helper exits after its idle period, the driver memory goes with it (see PLAN §2).

pub mod cleanup;
mod frozen;
pub mod history;
mod overlay;
pub mod pipeline;

use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::Instant;

use anyhow::Context as _;
use cf_core::capture_mode::CaptureMode;
use cf_core::capture_request::CaptureRequest;
use cf_core::config::Config;
use cf_core::geometry::Point;
use cf_core::geometry::Rect;
use cf_core::image::{self, Frame, Image};
use cf_core::naming::Source;
use cf_core::state::AppState;
use cf_render::Gpu;
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

use self::overlay::{Outcome, Overlay, OverlayOptions};
pub use self::overlay::{RecordChoices, Waker};
pub use self::pipeline::Delivery;
use crate::editor::{Captured, Editors};
use crate::pin::Pins;

/// Owns the overlay, the GPU device and capture state.
pub struct CaptureController {
    gpu: Option<Gpu>,
    overlay: Option<Overlay>,
    delayed: Option<(Instant, CaptureRequest)>,
    deliveries: Vec<JoinHandle<()>>,
    state_file: PathBuf,
    waker: Waker,
    editors: Editors,
    /// The window the user was in when the current capture was requested.
    source: Source,
    /// The open overlay chooses what to record.
    recording: bool,
    pins: Pins,
}

impl CaptureController {
    pub fn new(state_file: PathBuf, waker: Waker) -> Self {
        Self {
            gpu: None,
            overlay: None,
            delayed: None,
            deliveries: Vec::new(),
            state_file,
            editors: Editors::new(Waker::clone(&waker)),
            waker,
            source: Source::default(),
            recording: false,
            pins: Pins::default(),
        }
    }

    /// The GPU device, created on first use.
    ///
    /// # Errors
    /// When Direct3D / Direct2D can't be initialised.
    pub fn gpu(&mut self) -> anyhow::Result<&Gpu> {
        if self.gpu.is_none() {
            self.gpu = Some(Gpu::new().context("initialising the GPU")?);
        }
        self.gpu.as_ref().context("GPU unavailable")
    }

    /// Whether an overlay or editor is open or a delayed capture is pending.
    pub fn is_busy(&self) -> bool {
        self.is_capturing() || !self.editors.is_empty() || !self.pins.is_empty()
    }

    /// Whether an overlay is open or a delayed capture is pending. Open editors and pins
    /// don't stop a new capture: it opens in a window of its own.
    fn is_capturing(&self) -> bool {
        self.overlay.is_some() || self.delayed.is_some()
    }

    /// Starts a capture now, or schedules it when a delay is configured.
    pub fn request(
        &mut self,
        event_loop: &ActiveEventLoop,
        request: CaptureRequest,
        config: &Config,
        delivery: &Delivery,
    ) {
        if self.is_capturing() {
            tracing::debug!(?request, "already capturing; request ignored");
            return;
        }
        let delay = config.capture.delay();
        if delay.is_zero() {
            self.start(event_loop, request, config, delivery);
        } else {
            tracing::info!(delay_secs = delay.as_secs(), "capture scheduled");
            self.delayed = Some((Instant::now() + delay, request));
        }
    }

    /// When a delayed capture or an editor timer is due, if any.
    pub fn next_deadline(&self) -> Option<Instant> {
        [self.delayed.map(|(at, _)| at), self.editors.deadline()]
            .into_iter()
            .flatten()
            .min()
    }

    /// Starts a delayed capture once it is due.
    pub fn on_timer(&mut self, event_loop: &ActiveEventLoop, config: &Config, delivery: &Delivery) {
        if let Some((_, request)) = self.delayed.filter(|(at, _)| Instant::now() >= *at) {
            self.delayed = None;
            self.start(event_loop, request, config, delivery);
        }
        if let Some(gpu) = &self.gpu {
            self.editors.on_timer(gpu);
        }
        self.collect_editor_jobs();
    }

    /// Routes a window event to the overlay or an editor.
    pub fn on_window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        id: WindowId,
        event: WindowEvent,
        delivery: &Delivery,
    ) {
        let Some(gpu) = self.gpu.as_ref() else {
            return;
        };
        let outcome = match self.overlay.as_mut() {
            Some(overlay) if overlay.owns(id) => overlay.handle_event(gpu, id, event),
            _ => {
                if !self.pins.handle(gpu, id, &event) {
                    self.editors.handle(gpu, id, event);
                }
                for pinned in self.editors.take_pins() {
                    self.pins.open(event_loop, gpu, pinned);
                }
                self.collect_editor_jobs();
                return;
            }
        };
        match outcome {
            Outcome::Continue => {}
            Outcome::LoupeToggled(on) => crate::settings::remember_magnifier(on),
            Outcome::RecordChoicesChanged(choices) => {
                crate::settings::remember_record_choices(choices);
            }
            Outcome::Cancel => self.close_overlay(event_loop, None, delivery),
            Outcome::Capture(region) => self.close_overlay(event_loop, Some(region), delivery),
        }
    }

    fn collect_editor_jobs(&mut self) {
        let mut jobs = self.editors.take_jobs();
        jobs.extend(self.pins.take_jobs());
        if !jobs.is_empty() {
            self.deliveries.retain(|handle| !handle.is_finished());
            self.deliveries.extend(jobs);
        }
    }

    /// A background lookup (UI element, browser page) finished: let the overlay use it.
    pub fn on_wake(&mut self) {
        if let Some(overlay) = &mut self.overlay {
            overlay.on_targets_ready();
        }
        self.editors.on_wake();
    }

    /// Blocks until every capture handed to the delivery pipeline is saved/copied.
    pub fn wait_for_deliveries(&mut self) {
        for handle in self.deliveries.drain(..) {
            if handle.join().is_err() {
                tracing::error!("a delivery thread panicked");
            }
        }
    }

    fn start(
        &mut self,
        event_loop: &ActiveEventLoop,
        request: CaptureRequest,
        config: &Config,
        delivery: &Delivery,
    ) {
        self.source = cf_platform::foreground::source();
        self.recording = request == CaptureRequest::Record;
        let result = match request {
            CaptureRequest::Interactive | CaptureRequest::Record => {
                self.start_interactive(event_loop, config, delivery)
            }
            CaptureRequest::RepeatLast => self.repeat_last(config, delivery),
            CaptureRequest::OpenRecent(index) => {
                self.open_recent(event_loop, usize::from(index), delivery)
            }
            // Handled by the helper (they aren't captures).
            CaptureRequest::Settings
            | CaptureRequest::Home
            | CaptureRequest::Onboarding
            | CaptureRequest::OpenVideo
            | CaptureRequest::Quit => Ok(()),
        };
        if let Err(err) = result {
            tracing::error!("capture failed: {err:#}");
            self.overlay = None;
        }
    }

    fn start_interactive(
        &mut self,
        event_loop: &ActiveEventLoop,
        config: &Config,
        delivery: &Delivery,
    ) -> anyhow::Result<()> {
        let started = Instant::now();
        let include_cursor = config.capture.include_cursor;
        if config.capture.default_mode == CaptureMode::AllMonitors && !self.recording {
            let desktop = frozen::freeze(include_cursor)?;
            self.deliver_region(&desktop.frames, desktop.bounds, delivery, false);
            return Ok(());
        }
        // Capture the screen on a worker while the GPU device is created here.
        let freezing = std::thread::spawn(move || frozen::freeze(include_cursor));
        if self.gpu.is_none() {
            self.gpu = Some(Gpu::new().context("initialising the GPU")?);
        }
        let desktop = freezing
            .join()
            .map_err(|_| anyhow::anyhow!("screen capture thread panicked"))??;
        let gpu = self.gpu.as_ref().context("GPU unavailable")?;
        let options = OverlayOptions {
            mode: config.capture.default_mode,
            confirm_with_enter: config.capture.confirm_with_enter,
            show_loupe: config.capture.show_magnifier,
            look: config.appearance.look,
            record: self.recording,
            choices: RecordChoices::of(&config.recording),
        };
        let waker = self.waker.clone();
        self.overlay = Some(Overlay::open(event_loop, gpu, desktop, options, waker)?);
        tracing::info!(elapsed_ms = started.elapsed().as_millis(), "overlay shown");
        Ok(())
    }

    fn repeat_last(&mut self, config: &Config, delivery: &Delivery) -> anyhow::Result<()> {
        let Some(region) = AppState::load(&self.state_file).last_region else {
            tracing::info!("no previous region to repeat");
            return Ok(());
        };
        let desktop = frozen::freeze(config.capture.include_cursor)?;
        self.deliver_region(&desktop.frames, region, delivery, false);
        Ok(())
    }

    /// Opens a recent capture from history in the editor, on the monitor under the pointer.
    fn open_recent(
        &mut self,
        event_loop: &ActiveEventLoop,
        index: usize,
        delivery: &Delivery,
    ) -> anyhow::Result<()> {
        let store = delivery.history.as_ref().context("history is turned off")?;
        let image = store.load(index)?;
        if self.gpu.is_none() {
            self.gpu = Some(Gpu::new().context("initialising the GPU")?);
        }
        let gpu = self.gpu.as_ref().context("GPU unavailable")?;
        let pointer = cf_platform::cursor::position().unwrap_or(Point { x: 0, y: 0 });
        let capture = Captured {
            image,
            region: Rect::new(pointer.x, pointer.y, 1, 1),
            source: Source::default(),
        };
        self.editors
            .open(event_loop, gpu, &capture, delivery.editor.clone());
        Ok(())
    }

    fn close_overlay(
        &mut self,
        event_loop: &ActiveEventLoop,
        region: Option<Rect>,
        delivery: &Delivery,
    ) {
        let Some(overlay) = self.overlay.take() else {
            return;
        };
        // The bar may have switched between taking a screenshot and recording.
        let recording = overlay.records();
        self.recording = false;
        let frames = overlay.into_frames(); // drops windows and their GPU resources
        tracing::info!(captured = region.is_some(), recording, "overlay closed");
        let Some(region) = region else { return };
        if recording {
            crate::recorder::client::start(region);
            return;
        }
        let Some(image) = self.deliver_region(&frames, region, delivery, delivery.open_editor)
        else {
            return;
        };
        if let Some(gpu) = self.gpu.as_ref() {
            let capture = Captured {
                image,
                region,
                source: self.source.clone(),
            };
            self.editors
                .open(event_loop, gpu, &capture, delivery.editor.clone());
        }
    }

    /// Crops, remembers and delivers `region`; returns the image when `for_editor`.
    /// A toast is shown only when no editor opens.
    fn deliver_region(
        &mut self,
        frames: &[Frame],
        region: Rect,
        delivery: &Delivery,
        for_editor: bool,
    ) -> Option<Image> {
        self.remember(region);
        let Some(image) = image::crop(frames, region) else {
            tracing::warn!(?region, "empty capture region");
            return None;
        };
        let kept = for_editor.then(|| image.clone());
        let job = pipeline::Job {
            image,
            source: self.source.clone(),
            notify: delivery.toast && !for_editor,
        };
        self.deliveries.retain(|handle| !handle.is_finished());
        self.deliveries
            .extend(pipeline::deliver(job, delivery.clone()));
        kept
    }

    fn remember(&self, region: Rect) {
        let state = AppState {
            last_region: Some(region),
            ..AppState::load(&self.state_file)
        };
        if let Err(err) = state.save(&self.state_file) {
            tracing::warn!("could not save last region: {err}");
        }
    }
}
