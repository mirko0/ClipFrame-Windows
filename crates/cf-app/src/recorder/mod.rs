//! The recorder process (`clipframe.exe --recorder x,y,w,h`): records one screen area to
//! MP4 while showing the recording bar and a frame around the area, both kept out of the
//! recording. Started by the capture helper once the area is chosen; steered by the bar,
//! by the tray's hotkeys (messages on [`ipc::Channel::Recorder`]) and exits when done.

mod audio;
mod bar;
pub mod client;
mod engine;
mod glyphs;
mod output;
mod window;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use cf_core::config::Config;
use cf_core::geometry::Rect;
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
use self::output::Files;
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
    if let Err(err) = check_space(&files) {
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
    gpu: Option<Gpu>,
    bar: Option<BarWindow>,
    frame: Option<RegionFrame>,
    requests: Option<RequestWindow>,
    /// When the countdown ends.
    go_at: Option<Instant>,
    state: BarState,
    palette: Palette,
    finished: bool,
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
            hover: None,
        };
        let palette = Palette::of(config.appearance.look);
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
            gpu: None,
            bar: None,
            frame: None,
            requests: None,
            go_at: None,
            state,
            palette,
            finished: false,
        }
    }

    fn start(&mut self, event_loop: &ActiveEventLoop) -> anyhow::Result<()> {
        let proxy = self.proxy.clone();
        self.requests = Some(RequestWindow::create(
            ipc::Channel::Recorder,
            move |code| {
                if let Some(command) = RecorderCommand::from_code(code) {
                    let _ = proxy.send_event(RecorderEvent::Command(command));
                }
            },
        )?);
        let done = self.proxy.clone();
        self.engine = Some(engine::spawn(
            self.job(),
            Arc::clone(&self.control),
            move || {
                let _ = done.send_event(RecorderEvent::EngineDone);
            },
        )?);
        let gpu = self.gpu.insert(Gpu::new().context("initialising the GPU")?);
        let area = self.fitted.area;
        self.bar = Some(BarWindow::open(
            event_loop,
            gpu,
            area,
            self.monitor.work_area,
            self.state.audio,
        )?);
        self.frame = RegionFrame::show(area, FRAME_WIDTH, 0x00E5_484D)
            .inspect_err(|err| tracing::warn!("no frame around the recorded area: {err}"))
            .ok();
        match self.state.countdown {
            Some(n) => self.go_at = Some(Instant::now() + Duration::from_secs(u64::from(n))),
            None => self.go(),
        }
        Ok(())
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
        }
    }

    /// Stops recording; keeps the file when `keep`, else deletes it. Then exits.
    fn finish(&mut self, event_loop: &ActiveEventLoop, keep: bool) {
        if std::mem::replace(&mut self.finished, true) {
            return;
        }
        self.control.stop();
        self.bar = None;
        self.frame = None;
        let result = self.engine.take().map_or(Ok(()), |engine| {
            engine
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("the recording thread panicked")))
        });
        let _ = ipc::post_request(ipc::Channel::Tray, STOPPED_CODE);
        let recorded = std::fs::metadata(&self.files.screen).is_ok_and(|m| m.len() > 0);
        if keep && recorded {
            self.deliver(result.is_ok());
        } else {
            self.files.discard();
            if let Err(err) = result {
                notify("Recording failed", &format!("{err:#}"), None);
            }
        }
        event_loop.exit();
    }

    fn deliver(&self, complete: bool) {
        match self.files.publish() {
            Ok(video) => {
                tracing::info!(path = %video.display(), complete, "recording saved");
                if self.config.notifications.toast {
                    saved_toast(video, complete);
                }
            }
            Err(err) => {
                tracing::error!("could not save the recording: {err:#}");
                notify("Recording failed", &format!("{err:#}"), None);
            }
        }
    }

    fn redraw(&self) {
        if let Some(bar) = &self.bar {
            bar.window.request_redraw();
        }
    }

    fn on_window_event(&mut self, event_loop: &ActiveEventLoop, event: &WindowEvent) {
        match event {
            WindowEvent::RedrawRequested => {
                if let (Some(bar), Some(gpu)) = (&self.bar, &self.gpu) {
                    bar.paint(gpu, &self.state, &self.palette);
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(bar) = self.bar.as_mut() {
                    bar.resize(*size);
                    bar.window.request_redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                #[allow(clippy::cast_possible_truncation)] // window coordinates
                let hover = self
                    .bar
                    .as_ref()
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
        match (self.state.hover, &self.bar) {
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
        (!paused).then(|| now + Duration::from_millis(1000 - u64::from(elapsed.subsec_millis())))
    }
}

/// Below this, recording doesn't start.
const MIN_FREE: u64 = 500 << 20;
/// Below this, a warning is logged (about ten minutes of 1080p).
const LOW_FREE: u64 = 2 << 30;

fn check_space(files: &Files) -> anyhow::Result<()> {
    let Some(free) = cf_platform::record_frame::free_bytes(&files.project) else {
        return Ok(());
    };
    let mb = free >> 20;
    anyhow::ensure!(
        free >= MIN_FREE,
        "only {mb} MB free on the drive of {}",
        files.project.display()
    );
    if free < LOW_FREE {
        tracing::warn!(mb, "little disk space left for recording");
    }
    Ok(())
}

fn saved_toast(video: &std::path::Path, complete: bool) {
    let name = video
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let title = if complete {
        "Recording saved"
    } else {
        "Recording saved (it ended early)"
    };
    notify(title, &name, Some(video));
}

fn notify(title: &str, body: &str, video: Option<&std::path::Path>) {
    let toast = cf_platform::toast::Toast {
        title,
        body,
        image: None,
        open: video,
        folder: video.and_then(std::path::Path::parent),
    };
    if let Err(err) = cf_platform::toast::show(&toast) {
        tracing::debug!("no notification: {err}");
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
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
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
