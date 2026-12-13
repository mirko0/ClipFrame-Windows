//! The recorder process (`clipframe.exe --recorder x,y,w,h`): records one screen area to
//! MP4 while showing the recording bar and a frame around the area, both kept out of the
//! recording. Started by the capture helper once the area is chosen; steered by the bar,
//! by the tray's hotkeys (messages on [`ipc::Channel::Recorder`]) and exits when done.

mod audio;
mod bar;
pub mod client;
mod draw;
mod engine;
mod glyphs;
mod input;
mod layers;
mod output;
mod save;
mod webcam;
mod window;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use cf_core::config::Config;
use cf_core::geometry::Rect;
use cf_core::record::timeline::Timeline;
use cf_core::record::{self, Fitted, RecorderCommand};
use cf_platform::ipc::{self, RequestWindow};
use cf_platform::monitors::MonitorInfo;
use cf_platform::paths::AppPaths;
use cf_platform::record_frame::RegionFrame;
use cf_platform::single_instance::{InstanceError, SingleInstance};
use cf_render::Gpu;
use cf_render::video::VideoSpec;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use self::audio::Toggles;
use self::bar::{BarState, Button};
use self::engine::{AudioSettings, Control, Job};
use self::layers::{LayerSetup, Layers};
use self::output::Files;
use self::save::notify;
use self::window::BarWindow;
use crate::settings;
use crate::skin::Palette;

/// Command-line flag that starts the recorder.
pub const FLAG: &str = "--recorder";
/// Tray message codes: a recording started / ended (pause hotkeys on and off).
pub const STARTED_CODE: u32 = 7;
pub const STOPPED_CODE: u32 = 8;

const INSTANCE_NAME: &str = r"Local\ClipFrame.Recorder";
const COUNTDOWN: u32 = 3;
/// Width of the frame around the recorded area, in pixels.
const FRAME_WIDTH: i32 = 3;

#[derive(Debug)]
enum RecorderEvent {
    Command(RecorderCommand),
    /// The recording thread ended.
    EngineDone,
    /// Pointer or key input on the draw layer.
    DrawInput,
    /// The camera thread has a new frame for the webcam bubble.
    WebcamFrame,
}

pub fn run(paths: &AppPaths, region: Rect) -> anyhow::Result<()> {
    let _instance = match SingleInstance::acquire(INSTANCE_NAME) {
        Ok(instance) => instance,
        Err(InstanceError::AlreadyRunning) => {
            tracing::info!("a recording is already running");
            return Ok(());
        }
        Err(err) => return Err(err).context("checking for a running recorder"),
    };
    if !cf_render::video::capture_supported() {
        anyhow::bail!("this version of Windows can't record the screen");
    }
    let config = settings::load_config(&paths.config_file);
    settings::use_config_file(&paths.config_file);
    let monitors = cf_platform::monitors::enumerate().context("listing monitors")?;
    let rects: Vec<Rect> = monitors.iter().map(|m| m.rect).collect();
    let fitted = record::fit(region, &rects).context("the area is on no monitor")?;
    let files = Files::prepare(&config, paths, &cf_platform::foreground::source())?;
    if let Err(err) = save::check_space(&files) {
        files.discard();
        notify("Not enough disk space to record", &format!("{err:#}"), None);
        return Err(err);
    }
    tracing::info!(?fitted, project = %files.project.display(), "recording requested");
    let event_loop = EventLoop::<RecorderEvent>::with_user_event()
        .build()
        .context("creating the event loop")?;
    let proxy = event_loop.create_proxy();
    let mut recorder = Recorder::new(config, files, fitted, monitors[fitted.monitor], proxy);
    event_loop
        .run_app(&mut recorder)
        .context("running the event loop")?;
    Ok(())
}

struct Recorder {
    config: Config,
    files: Files,
    fitted: Fitted,
    monitor: MonitorInfo,
    proxy: EventLoopProxy<RecorderEvent>,
    control: Arc<Control>,
    toggles: Arc<Toggles>,
    engine: Option<JoinHandle<anyhow::Result<()>>>,
    /// The windows and layers, once started.
    live: Option<Live>,
    /// When the countdown ends.
    go_at: Option<Instant>,
    state: BarState,
    finished: bool,
}

/// What exists while recording: the GPU, the windows and the overlay layers.
struct Live {
    gpu: Gpu,
    bar: Option<BarWindow>,
    _frame: Option<RegionFrame>,
    _requests: RequestWindow,
    layers: Layers,
    palette: Palette,
}

impl Recorder {
    fn new(
        config: Config,
        files: Files,
        fitted: Fitted,
        monitor: MonitorInfo,
        proxy: EventLoopProxy<RecorderEvent>,
    ) -> Self {
        let state = BarState {
            countdown: config.recording.countdown.then_some(COUNTDOWN),
            elapsed: Duration::ZERO,
            paused: false,
            mic: config.recording.microphone,
            system: config.recording.system_audio,
            audio: config.recording.microphone || config.recording.system_audio,
            drawing: false,
            webcam: None,
            hover: None,
        };
        let toggles = Arc::new(Toggles {
            system: state.system.into(),
            mic: state.mic.into(),
        });
        Self {
            config,
            files,
            fitted,
            monitor,
            proxy,
            control: Arc::new(Control::default()),
            toggles,
            engine: None,
            live: None,
            go_at: None,
            state,
            finished: false,
        }
    }

    fn start(&mut self, event_loop: &ActiveEventLoop) -> anyhow::Result<()> {
        let proxy = self.proxy.clone();
        let requests = RequestWindow::create(ipc::Channel::Recorder, move |code| {
            if let Some(command) = RecorderCommand::from_code(code) {
                let _ = proxy.send_event(RecorderEvent::Command(command));
            }
        })?;
        let done = self.proxy.clone();
        self.engine = Some(engine::spawn(
            self.job(),
            Arc::clone(&self.control),
            move || {
                let _ = done.send_event(RecorderEvent::EngineDone);
            },
        )?);
        let gpu = Gpu::new().context("initialising the GPU")?;
        let layers = self.start_layers(event_loop, &gpu);
        self.state.webcam = layers.webcam_shown();
        let area = self.fitted.area;
        let bar = BarWindow::open(
            event_loop,
            &gpu,
            area,
            self.monitor.work_area,
            self.state.features(),
        )?;
        let frame = RegionFrame::show(area, FRAME_WIDTH, 0x00E5_484D)
            .inspect_err(|err| tracing::warn!("no frame around the recorded area: {err}"))
            .ok();
        self.live = Some(Live {
            gpu,
            bar: Some(bar),
            _frame: frame,
            _requests: requests,
            layers,
            palette: Palette::of(self.config.appearance.look),
        });
        match self.state.countdown {
            Some(n) => self.go_at = Some(Instant::now() + Duration::from_secs(u64::from(n))),
            None => self.go(),
        }
        Ok(())
    }

    fn start_layers(&self, event_loop: &ActiveEventLoop, gpu: &Gpu) -> Layers {
        let (draw, frame) = (self.proxy.clone(), self.proxy.clone());
        let setup = LayerSetup {
            area: self.fitted.area,
            overlays: &self.config.recording.overlays,
            project: &self.files.project,
            wake_draw: Box::new(move || {
                let _ = draw.send_event(RecorderEvent::DrawInput);
            }),
            wake_webcam: Box::new(move || {
                let _ = frame.send_event(RecorderEvent::WebcamFrame);
            }),
        };
        Layers::start(event_loop, gpu, setup, &self.control)
    }

    fn job(&self) -> Job {
        let recording = &self.config.recording;
        let area = self.fitted.area;
        let (width, height) = (
            u32::try_from(area.width).unwrap_or(0),
            u32::try_from(area.height).unwrap_or(0),
        );
        let fps = recording.frame_rate.fps();
        let high = recording.quality == cf_core::config::VideoQuality::High;
        Job {
            monitor: self.monitor.handle,
            crop: (
                u32::try_from(self.fitted.crop.x).unwrap_or(0),
                u32::try_from(self.fitted.crop.y).unwrap_or(0),
            ),
            video: VideoSpec {
                width,
                height,
                fps,
                bitrate: record::bitrate(width, height, fps, high),
                hevc: recording.hevc,
            },
            cursor: recording.show_cursor,
            file: self.files.screen.clone(),
            audio: self.state.audio.then(|| AudioSettings {
                toggles: Arc::clone(&self.toggles),
                mic_device: recording.microphone_device.clone(),
                folder: self.files.project.clone(),
            }),
        }
    }

    /// The countdown ended: recording time starts.
    fn go(&mut self) {
        self.go_at = None;
        self.state.countdown = None;
        self.control.go();
        let _ = ipc::post_request(ipc::Channel::Tray, STARTED_CODE);
        tracing::info!("recording");
        self.redraw();
    }

    fn command(&mut self, event_loop: &ActiveEventLoop, command: RecorderCommand) {
        match command {
            RecorderCommand::Stop if self.state.countdown.is_some() => {
                self.finish(event_loop, false);
            }
            RecorderCommand::Stop => self.finish(event_loop, true),
            RecorderCommand::Cancel => self.finish(event_loop, false),
            RecorderCommand::TogglePause => {
                if self.state.countdown.is_none() {
                    self.state.paused = self.control.toggle_pause();
                    tracing::info!(paused = self.state.paused, "recording paused/resumed");
                    self.redraw();
                }
            }
            RecorderCommand::ToggleDraw => {
                let now = self.control.now_ms();
                if self.state.countdown.is_none()
                    && let Some(live) = self.live.as_mut()
                {
                    live.layers.toggle_draw(now);
                    self.sync_layers();
                }
            }
        }
    }

    /// Copies the layers' on/off states to the bar.
    fn sync_layers(&mut self) {
        let Some(live) = self.live.as_ref() else {
            return;
        };
        let (drawing, webcam) = (live.layers.is_drawing(), live.layers.webcam_shown());
        if (drawing, webcam) != (self.state.drawing, self.state.webcam) {
            self.state.drawing = drawing;
            self.state.webcam = webcam;
            self.redraw();
        }
    }

    fn click(&mut self, event_loop: &ActiveEventLoop, button: Button) {
        match button {
            Button::Pause => self.command(event_loop, RecorderCommand::TogglePause),
            Button::Stop => self.command(event_loop, RecorderCommand::Stop),
            Button::Cancel => self.command(event_loop, RecorderCommand::Cancel),
            Button::Mic => {
                self.state.mic = !self.state.mic;
                self.toggles.mic.store(self.state.mic, Ordering::Relaxed);
                self.redraw();
            }
            Button::System => {
                self.state.system = !self.state.system;
                self.toggles
                    .system
                    .store(self.state.system, Ordering::Relaxed);
                self.redraw();
            }
            Button::Draw => self.command(event_loop, RecorderCommand::ToggleDraw),
            Button::Webcam => {
                let now = self.control.now_ms();
                if let Some(live) = self.live.as_mut() {
                    live.layers.toggle_webcam(now);
                }
                self.sync_layers();
            }
        }
    }

    /// Stops recording; keeps the files when `keep`, else deletes them. Then exits.
    fn finish(&mut self, event_loop: &ActiveEventLoop, keep: bool) {
        if std::mem::replace(&mut self.finished, true) {
            return;
        }
        self.control.stop();
        let layers = self.live.take().map(|live| live.layers);
        let result = self.engine.take().map_or(Ok(()), |engine| {
            engine
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("the recording thread panicked")))
        });
        let _ = ipc::post_request(ipc::Channel::Tray, STOPPED_CODE);
        let mut timeline = self.timeline();
        if let Some(layers) = layers {
            let end = timeline.duration_ms;
            layers.finish(&mut timeline, end);
        }
        let recorded = std::fs::metadata(&self.files.screen).is_ok_and(|m| m.len() > 0);
        if keep && recorded {
            save::deliver(&self.config, &self.files, &timeline, result.is_ok());
        } else {
            self.files.discard();
            if let Err(err) = result {
                notify("Recording failed", &format!("{err:#}"), None);
            }
        }
        event_loop.exit();
    }

    /// The timeline of the recording just stopped, without the layers' logs.
    fn timeline(&self) -> Timeline {
        let recording = &self.config.recording;
        let area = self.fitted.area;
        let has = |name: &str| self.files.project.join(name).exists();
        Timeline {
            app_version: env!("CARGO_PKG_VERSION").into(),
            width: u32::try_from(area.width).unwrap_or(0),
            height: u32::try_from(area.height).unwrap_or(0),
            fps: recording.frame_rate.fps(),
            duration_ms: self.control.now_ms(),
            pauses_ms: self.control.pauses_ms(),
            system_audio: has("system.m4a"),
            microphone: has("mic.m4a"),
            show_clicks: recording.overlays.show_clicks,
            keys: recording.overlays.keys,
            stroke_fade_ms: recording.overlays.drawing_fade_ms(),
            ..Timeline::default()
        }
    }

    fn bar(&self) -> Option<&BarWindow> {
        self.live.as_ref()?.bar.as_ref()
    }

    fn redraw(&self) {
        if let Some(bar) = self.bar() {
            bar.window.request_redraw();
        }
    }

    fn on_window_event(&mut self, event_loop: &ActiveEventLoop, event: &WindowEvent) {
        match event {
            WindowEvent::RedrawRequested => {
                if let Some(live) = &self.live
                    && let Some(bar) = &live.bar
                {
                    bar.paint(&live.gpu, &self.state, &live.palette);
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(bar) = self.live.as_mut().and_then(|l| l.bar.as_mut()) {
                    bar.resize(*size);
                    bar.window.request_redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                #[allow(clippy::cast_possible_truncation)] // window coordinates
                let hover = self
                    .bar()
                    .and_then(|b| b.hit((position.x as f32, position.y as f32)));
                if hover != self.state.hover {
                    self.state.hover = hover;
                    self.redraw();
                }
            }
            WindowEvent::CursorLeft { .. } => {
                self.state.hover = None;
                self.redraw();
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => self.press(event_loop),
            _ => {}
        }
    }

    /// A left click on the bar: a button, or the start of dragging it.
    fn press(&mut self, event_loop: &ActiveEventLoop) {
        match (self.state.hover, self.bar()) {
            (Some(button), _) => self.click(event_loop, button),
            (None, Some(bar)) => {
                let _ = bar.window.drag_window();
            }
            (None, None) => {}
        }
    }

    /// When the bar next needs repainting (the countdown or the clock ticks).
    fn next_tick(&mut self) -> Option<Instant> {
        let now = Instant::now();
        if let Some(at) = self.go_at {
            let left = at.saturating_duration_since(now);
            let shown = u32::try_from(left.as_millis().div_ceil(1000)).unwrap_or(0);
            if self.state.countdown != Some(shown) {
                self.state.countdown = Some(shown);
                self.redraw();
            }
            let step = Duration::from_secs(u64::from(shown.saturating_sub(1)));
            return Some(at.checked_sub(step).unwrap_or(now));
        }
        let (elapsed, paused) = self.control.elapsed();
        if elapsed.as_secs() != self.state.elapsed.as_secs() {
            self.redraw();
        }
        self.state.elapsed = elapsed;
        let clock = (!paused)
            .then(|| now + Duration::from_millis(1000 - u64::from(elapsed.subsec_millis())));
        let layers = self.live.as_mut().and_then(|live| {
            let t = self.control.now_ms();
            live.layers.on_timer(t);
            live.layers.next_redraw(t)
        });
        match (clock, layers) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn on_layer_event(&mut self, event: &RecorderEvent) {
        let now = self.control.now_ms();
        let Some(live) = self.live.as_mut() else {
            return;
        };
        match event {
            RecorderEvent::DrawInput => {
                if live.layers.on_draw_input(now) {
                    self.sync_layers();
                }
            }
            RecorderEvent::WebcamFrame => live.layers.on_webcam_frame(&live.gpu),
            _ => {}
        }
    }
}

impl ApplicationHandler<RecorderEvent> for Recorder {
    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        if cause == StartCause::Init {
            if let Err(err) = self.start(event_loop) {
                tracing::error!("could not start recording: {err:#}");
                self.finish(event_loop, false);
            }
        } else if self.go_at.is_some_and(|at| Instant::now() >= at) {
            self.go();
        }
    }

    fn resumed(&mut self, _event_loop: &ActiveEventLoop) {}

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: RecorderEvent) {
        match event {
            RecorderEvent::Command(command) => self.command(event_loop, command),
            // The thread ended without being asked to: keep what was recorded.
            RecorderEvent::EngineDone => self.finish(event_loop, true),
            other => self.on_layer_event(&other),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let now = self.control.now_ms();
        if let Some(live) = self.live.as_mut()
            && live.layers.bubble_event(id, &event, now, &live.gpu)
        {
            return;
        }
        self.on_window_event(event_loop, &event);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.finished {
            return;
        }
        let next = self.next_tick();
        event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}
