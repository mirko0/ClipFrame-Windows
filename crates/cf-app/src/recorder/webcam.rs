//! The webcam while recording: a thread reads the camera and writes `webcam.mp4` on the
//! recording clock (its own track, so the editor can move, resize or hide the bubble), and
//! a round, draggable preview bubble shows it on screen, kept out of the screen recording.
//! Where the bubble is, and when it was hidden, goes to `timeline.json`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use cf_core::geometry::Rect;
use cf_core::record::timeline::{CursorSample, Webcam};
use cf_core::record::{self, FramePacer};
use cf_render::video::{Container, Mp4Writer, VideoDevice, VideoSpec, WebcamReader};
use cf_render::{Gpu, GpuImage, ImageMask, RectF, WindowSurface};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event_loop::ActiveEventLoop;
use winit::platform::windows::WindowAttributesExtWindows as _;
use winit::window::{Window, WindowLevel};

use super::engine::Control;

/// Frames per second written.
const FPS: u32 = 30;
/// Bubble diameter at 100 % scale.
const BUBBLE: f64 = 180.0;
/// Space between the bubble and the area's corner.
const MARGIN: i32 = 24;
/// The preview is refreshed at most this often.
const PREVIEW_EVERY: Duration = Duration::from_millis(30);

/// The newest camera frame, for the preview.
#[derive(Debug, Default)]
pub struct Latest {
    pub pixels: Vec<u8>,
    pub size: (u32, u32),
    pub serial: u64,
}

/// What the camera thread needs.
pub struct WebcamJob {
    pub camera: Option<String>,
    pub file: PathBuf,
    pub control: Arc<Control>,
    pub latest: Arc<Mutex<Latest>>,
    /// Called (throttled) when a new frame is in `latest`.
    pub notify: Box<dyn Fn() + Send>,
}

/// Starts the camera thread; it records until `control` stops. Its result says whether
/// anything was written.
pub fn spawn(job: WebcamJob) -> std::io::Result<JoinHandle<anyhow::Result<bool>>> {
    std::thread::Builder::new()
        .name("recorder-webcam".into())
        .spawn(move || {
            let result = run(&job);
            if let Err(err) = &result {
                tracing::warn!("webcam recording stopped: {err:#}");
            }
            result
        })
}

fn run(job: &WebcamJob) -> anyhow::Result<bool> {
    let mut reader = WebcamReader::open(job.camera.as_deref()).context("opening the camera")?;
    let (w, h) = reader.size();
    let spec = VideoSpec {
        width: w & !1,
        height: h & !1,
        fps: FPS,
        bitrate: record::bitrate(w, h, FPS, false),
        hevc: false,
    };
    let device = VideoDevice::new().context("creating the webcam device")?;
    let mut writer = Mp4Writer::create(
        &job.file,
        Some((&device, spec)),
        None,
        Container::Fragmented,
    )
    .context("starting the webcam encoder")?;
    let mut pacer = FramePacer::new(FPS);
    let mut frame = Vec::new();
    let mut wrote = false;
    let mut shown_at: Option<Instant> = None;
    while !job.control.stopped() {
        let Some(time) = reader.read(&mut frame).context("reading the camera")? else {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        };
        if let Some(position) = job.control.position(time).filter(|&p| pacer.take(p)) {
            writer.write_pixels(&frame, w as usize * 4, position)?;
            wrote = true;
        }
        if shown_at.is_none_or(|at| at.elapsed() >= PREVIEW_EVERY) {
            shown_at = Some(Instant::now());
            share(&job.latest, &mut frame, (w, h));
            (job.notify)();
        }
    }
    writer.finish().context("finishing webcam.mp4")?;
    Ok(wrote)
}

fn share(latest: &Mutex<Latest>, frame: &mut Vec<u8>, size: (u32, u32)) {
    let mut latest = latest.lock().unwrap_or_else(PoisonError::into_inner);
    std::mem::swap(&mut latest.pixels, frame);
    latest.size = size;
    latest.serial += 1;
}

/// The on-screen bubble.
pub struct Bubble {
    // Field order matters: the surface must be released before its window.
    surface: WindowSurface,
    image: Option<GpuImage>,
    serial: u64,
    pub window: Window,
    diameter: u32,
    area: Rect,
    positions: Vec<CursorSample>,
    hidden: Vec<[u64; 2]>,
    hidden_since: Option<u64>,
}

impl Bubble {
    /// Opens the bubble in the bottom-right corner of the recorded `area`.
    pub fn open(event_loop: &ActiveEventLoop, gpu: &Gpu, area: Rect) -> anyhow::Result<Self> {
        let attributes = Window::default_attributes()
            .with_title("ClipFrame webcam")
            .with_decorations(false)
            .with_resizable(false)
            .with_visible(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_skip_taskbar(true)
            .with_position(PhysicalPosition::new(area.x, area.y));
        let window = event_loop.create_window(attributes)?;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // small size
        let diameter = (BUBBLE * window.scale_factor()).round() as u32;
        let _ = window.request_inner_size(PhysicalSize::new(diameter, diameter));
        let side = i32::try_from(diameter).unwrap_or(180);
        let at = (
            (area.right() - side - MARGIN).max(area.x),
            (area.bottom() - side - MARGIN).max(area.y),
        );
        window.set_outer_position(PhysicalPosition::new(at.0, at.1));
        let hwnd = super::window::hwnd(&window);
        cf_platform::window_shape::set_ellipse(hwnd, side, side);
        if !cf_platform::record_frame::exclude_from_capture(hwnd) {
            tracing::warn!("this Windows version shows the webcam bubble in recordings");
        }
        window.set_visible(true);
        let surface = WindowSurface::new(gpu, &window, (diameter, diameter), 13.0)?;
        Ok(Self {
            surface,
            image: None,
            serial: 0,
            window,
            diameter,
            area,
            positions: vec![CursorSample {
                t: 0,
                x: at.0 - area.x,
                y: at.1 - area.y,
            }],
            hidden: Vec::new(),
            hidden_since: None,
        })
    }

    /// Takes a new camera frame for the preview, if there is one.
    pub fn take_frame(&mut self, gpu: &Gpu, latest: &Mutex<Latest>) {
        let latest = latest.lock().unwrap_or_else(PoisonError::into_inner);
        if latest.serial == self.serial || latest.pixels.is_empty() {
            return;
        }
        self.serial = latest.serial;
        let (w, h) = latest.size;
        let fits = self
            .image
            .as_ref()
            .is_some_and(|i| (i.width(), i.height()) == (w, h));
        if !fits {
            self.image = GpuImage::blank(gpu, w, h)
                .inspect_err(|err| tracing::warn!("no webcam preview: {err}"))
                .ok();
        }
        if let Some(image) = &self.image
            && let Err(err) = image.update(&latest.pixels, w as usize * 4)
        {
            tracing::debug!("webcam preview not updated: {err}");
        }
        self.window.request_redraw();
    }

    /// Draws the newest frame, cropped to a centred square.
    pub fn paint(&self, gpu: &Gpu) {
        let result = self.surface.draw(gpu, |canvas| {
            canvas.clear(cf_render::Color::rgba8(0x20, 0x20, 0x20, 0xFF));
            let Some(image) = &self.image else { return };
            #[allow(clippy::cast_precision_loss)] // pixel sizes
            let (w, h, d) = (
                image.width() as f32,
                image.height() as f32,
                self.diameter as f32,
            );
            let side = w.min(h);
            let src = RectF::new((w - side) / 2.0, (h - side) / 2.0, side, side);
            let dest = RectF::new(0.0, 0.0, d, d);
            canvas.draw_image_masked(image, dest, Some(src), ImageMask::Ellipse, 1.0);
        });
        if let Err(err) = result {
            tracing::debug!("could not draw the webcam bubble: {err:#}");
        }
    }

    /// The bubble was moved to desktop position `at` at recording time `t`.
    pub fn moved(&mut self, t: u64, at: PhysicalPosition<i32>) {
        let sample = CursorSample {
            t,
            x: at.x - self.area.x,
            y: at.y - self.area.y,
        };
        match self.positions.last_mut() {
            Some(last) if last.t == t => *last = sample,
            _ => self.positions.push(sample),
        }
    }

    /// Whether the bubble is showing.
    pub fn is_shown(&self) -> bool {
        self.hidden_since.is_none()
    }

    /// Shows or hides the bubble at recording time `t` (the editor hides it then too).
    pub fn set_shown(&mut self, shown: bool, t: u64) {
        match (shown, self.hidden_since) {
            (true, Some(from)) => {
                self.hidden.push([from, t]);
                self.hidden_since = None;
            }
            (false, None) => self.hidden_since = Some(t),
            _ => return,
        }
        self.window.set_visible(shown);
    }

    /// The bubble's log for `timeline.json`, ending at `end` (ms).
    pub fn finish(mut self, end: u64) -> Webcam {
        if let Some(from) = self.hidden_since.take() {
            self.hidden.push([from, end]);
        }
        Webcam {
            file: "webcam.mp4".into(),
            size: self.diameter,
            positions: std::mem::take(&mut self.positions),
            hidden: std::mem::take(&mut self.hidden),
        }
    }
}
