//! The video editor: opens a recording project in the capture helper, plays it with its
//! layers, edits the cut, zooms, annotations, frame and sound, and exports MP4 or GIF.
//!
//! Times: the project keeps layers in source time (the recording); the timeline, play
//! position and export use output time (after cuts and speed changes).

pub mod compose;
mod edit;
pub mod export;
mod frames;
pub mod media;
mod mixer;
mod player;
mod session;
mod timeline;
mod ui;
mod waveform;
mod window;

use std::path::Path;
use std::time::{Duration, Instant};

use cf_core::annotate::Vec2;
use cf_core::video::{History, Project, layout};
use cf_render::{Color, Gpu, GpuImage, RectF, WindowSurface};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowId};

use self::compose::{Frames, Scene};
use self::export::Export;
use self::frames::FrameSource;
use self::media::Media;
use self::player::Player;
use self::session::Session;
use self::timeline::Timeline;
use self::ui::{Hit, Layout};
use self::waveform::Waveform;
use crate::capture::Waker;
use crate::skin::Palette;

const UI_TEXT_PX: f32 = 13.0;
/// How long a status note stays.
const STATUS_TIME: Duration = Duration::from_millis(3500);

/// Whether the editor stays open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Continue,
    Close,
}

/// Decoded pictures on the GPU.
#[derive(Default)]
struct Pictures {
    screen: Option<(GpuImage, (u32, u32))>,
    webcam: Option<(GpuImage, (u32, u32))>,
    serial: u64,
}

/// Pointer and drag state.
#[derive(Default)]
struct Pointer {
    at: (f32, f32),
    hover: Option<Hit>,
    /// Drawing an annotation in the preview.
    drawing: bool,
    /// Dragging a crop rectangle (start, in video pixels).
    crop_from: Option<(f32, f32)>,
    /// The project before the current gesture (for undo).
    before: Option<Project>,
}

/// One open recording.
pub struct VideoEditor {
    // Field order matters: the surface must be released before its window.
    surface: WindowSurface,
    window: Window,
    media: Media,
    project: Project,
    history: History<Project>,
    frames: FrameSource,
    pictures: Pictures,
    player: Player,
    waveform: Waveform,
    session: Session,
    timeline: Timeline,
    pointer: Pointer,
    ui: UiState,
}

/// Smaller bits of the editor's state.
struct UiState {
    palette: Palette,
    /// Output time shown (ms).
    position: u64,
    waker: Waker,
    cropping: bool,
    export: Option<Export>,
    status: Option<(String, Instant)>,
}

impl VideoEditor {
    /// Opens the project in `dir`.
    ///
    /// # Errors
    /// When the recording can't be read or the window can't be made.
    pub fn open(
        event_loop: &ActiveEventLoop,
        gpu: &Gpu,
        dir: &Path,
        look: cf_core::config::Look,
        waker: &Waker,
    ) -> anyhow::Result<Self> {
        let (media, project) = Media::load(dir)?;
        let window = window::create(event_loop, &media.name())?;
        let size = window.inner_size();
        let scale = window::scale_of(&window);
        let surface =
            WindowSurface::new(gpu, &window, (size.width, size.height), UI_TEXT_PX * scale)?;
        let frames = FrameSource::start(&media.screen(), media.webcam.clone(), waker.clone())?;
        let has_sound = media.timeline.system_audio || media.timeline.microphone;
        let player = Player::new(media.dir.clone(), project.sequence.duration(), has_sound);
        let mut session = Session::new(media.video);
        session.load(&project, 0);
        let editor = Self {
            surface,
            window,
            waveform: Waveform::start(&media.dir, waker.clone()),
            frames,
            pictures: Pictures::default(),
            player,
            session,
            timeline: Timeline::default(),
            pointer: Pointer::default(),
            history: History::default(),
            ui: UiState {
                palette: Palette::of(look),
                position: 0,
                waker: waker.clone(),
                cropping: false,
                export: None,
                status: None,
            },
            media,
            project,
        };
        editor.frames.want(editor.source_time(0));
        editor.window.set_visible(true);
        editor.window.focus_window();
        Ok(editor)
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    /// Whether an export is still writing.
    pub fn is_exporting(&self) -> bool {
        self.ui.export.as_ref().is_some_and(Export::is_running)
    }

    /// The next moment [`Self::on_timer`] has work.
    pub fn deadline(&self) -> Option<Instant> {
        let status = self.ui.status.as_ref().map(|(_, at)| *at + STATUS_TIME);
        [self.player.next_frame(), status]
            .into_iter()
            .flatten()
            .min()
    }

    /// Advances playback and clears an old status note.
    pub fn on_timer(&mut self) {
        if self.player.is_playing() {
            let at = self.player.position();
            self.ui.position = at;
            self.frames.want(self.source_time(at));
            if !self.player.is_playing() {
                self.paused();
            }
            self.window.request_redraw();
        }
        if self
            .ui
            .status
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() >= STATUS_TIME)
        {
            self.ui.status = None;
            self.window.request_redraw();
        }
    }

    /// A worker finished something (a frame, the waveform, export progress).
    pub fn on_wake(&mut self) {
        self.check_export();
        self.window.request_redraw();
    }

    /// Saves the edit before the window closes.
    pub fn close(&mut self) {
        self.player.pause();
        self.store_session();
        self.save();
    }

    pub fn handle_event(&mut self, gpu: &Gpu, event: WindowEvent) -> Outcome {
        match event {
            WindowEvent::RedrawRequested => self.render(gpu),
            WindowEvent::CloseRequested => return Outcome::Close,
            WindowEvent::Resized(size) => {
                if let Err(err) = self.surface.resize((size.width, size.height)) {
                    tracing::warn!("could not resize the video editor: {err:#}");
                }
                self.window.request_redraw();
            }
            WindowEvent::CursorMoved { position, .. } => {
                #[allow(clippy::cast_possible_truncation)] // window pixels
                self.pointer_moved((position.x as f32, position.y as f32));
            }
            WindowEvent::CursorLeft { .. } => self.pointer.hover = None,
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => match state {
                ElementState::Pressed => return self.pressed(),
                ElementState::Released => self.released(),
            },
            WindowEvent::KeyboardInput { event, .. } => return self.key(&event),
            _ => {}
        }
        Outcome::Continue
    }

    fn render(&mut self, gpu: &Gpu) {
        self.upload(gpu);
        let layout = self.layout();
        let result = self.surface.draw(gpu, |canvas| {
            canvas.clear(self.ui.palette.canvas);
            self.paint_preview(canvas, &layout);
            let peaks = self.waveform.peaks();
            let view = timeline::View {
                project: &self.project,
                palette: &self.ui.palette,
                peaks: &peaks,
                position: self.position_now(),
                state: &self.timeline,
            };
            timeline::paint(canvas, layout.timeline, layout.s, &view);
            ui::paint(canvas, &layout, &self.look());
        });
        if let Err(err) = result {
            tracing::warn!("video editor frame failed: {err:#}");
        }
    }

    /// Moves the newest decoded pictures to the GPU.
    fn upload(&mut self, gpu: &Gpu) {
        let decoded = self.frames.latest();
        if decoded.serial == self.pictures.serial {
            return;
        }
        self.pictures.serial = decoded.serial;
        put(
            gpu,
            &mut self.pictures.screen,
            &decoded.screen,
            decoded.screen_size,
        );
        if !decoded.webcam.is_empty() {
            put(
                gpu,
                &mut self.pictures.webcam,
                &decoded.webcam,
                decoded.webcam_size,
            );
        }
    }

    fn paint_preview(&self, canvas: &cf_render::Canvas<'_>, layout: &Layout) {
        let Some((screen, _)) = &self.pictures.screen else {
            return;
        };
        let (shown, into) = self.preview_scene(layout);
        let frames = Frames {
            screen,
            webcam: self
                .pictures
                .webcam
                .as_ref()
                .map(|(image, size)| (image, *size)),
        };
        let scene = Scene {
            project: &shown,
            timeline: &self.media.timeline,
            video: self.media.video,
            annotations: self.player.is_playing(),
        };
        let t = self.frames.latest().t;
        compose::paint(canvas, &scene, &frames, t, into);
        if self.player.is_playing() {
            return;
        }
        let (k, offset, clip) = compose::video_transform(&scene, into, t);
        canvas.push_clip(clip);
        canvas.set_transform(k, offset);
        if self.ui.cropping {
            self.paint_crop(canvas, k);
        } else {
            edit::paint_session(canvas, &self.session, screen, k);
        }
        canvas.reset_transform();
        canvas.pop_clip();
    }

    /// The project as the preview shows it (whole and unzoomed while cropping) and where.
    fn preview_scene(&self, layout: &Layout) -> (Project, RectF) {
        let mut shown = self.project.clone();
        if self.ui.cropping {
            shown.frame.crop = None;
            shown.frame.padding = 0;
            shown.zooms.clear();
        }
        let canvas = layout::canvas_size(self.media.video, &shown.frame);
        let area = layout.preview.inflate(-16.0 * layout.s);
        #[allow(clippy::cast_precision_loss)] // pixel sizes
        let (k, (x, y)) = layout::fit((canvas.0 as f32, canvas.1 as f32), (area.w, area.h));
        #[allow(clippy::cast_precision_loss)]
        let into = RectF::new(
            area.x + x,
            area.y + y,
            canvas.0 as f32 * k,
            canvas.1 as f32 * k,
        );
        (shown, into)
    }

    #[allow(clippy::cast_precision_loss)] // pixel sizes
    fn paint_crop(&self, canvas: &cf_render::Canvas<'_>, k: f32) {
        let crop = layout::crop_of(self.media.video, self.project.frame.crop);
        let rect = RectF::new(crop.x as f32, crop.y as f32, crop.w as f32, crop.h as f32);
        let whole = RectF::new(
            0.0,
            0.0,
            self.media.video.0 as f32,
            self.media.video.1 as f32,
        );
        canvas.fill_outside(whole, &[rect], 0.0, Color::rgba8(0, 0, 0, 0x99));
        canvas.stroke_rect(
            rect,
            &cf_render::Stroke {
                width: 2.0 / k,
                color: crate::editor::render::accent(),
                dash: cf_render::LineDash::Solid,
            },
        );
    }

    /// Window point → screen-video pixels (at the shown moment).
    fn to_video(&self, p: (f32, f32)) -> Vec2 {
        let layout = self.layout();
        let (shown, into) = self.preview_scene(&layout);
        let scene = Scene {
            project: &shown,
            timeline: &self.media.timeline,
            video: self.media.video,
            annotations: false,
        };
        let (k, offset, _) = compose::video_transform(&scene, into, self.session.at());
        Vec2::new((p.0 - offset.0) / k, (p.1 - offset.1) / k)
    }

    fn layout(&self) -> Layout {
        let (w, h) = self.surface.size();
        #[allow(clippy::cast_precision_loss)] // window sizes
        Layout::new((w as f32, h as f32), window::scale_of(&self.window))
    }

    fn look(&self) -> ui::Look<'_> {
        let position = self.position_now();
        let (clip, _) = self.project.sequence.locate(position);
        ui::Look {
            project: &self.project,
            palette: &self.ui.palette,
            tool: self.session.state.tool(),
            cropping: self.ui.cropping,
            playing: self.player.is_playing(),
            position,
            duration: self.project.sequence.duration(),
            speed: self
                .project
                .sequence
                .clips()
                .get(clip)
                .map_or(1.0, |c| c.speed),
            zoom: self.timeline.selected_zoom,
            hover: self.pointer.hover,
            can_undo: self.history.can_undo(),
            can_redo: self.history.can_redo(),
            exporting: self
                .ui
                .export
                .as_ref()
                .filter(|e| e.is_running())
                .map(|e| e.progress.fraction()),
            status: self.ui.status.as_ref().map(|(text, _)| text.as_str()),
            gif_estimate: self.gif_estimate(),
        }
    }

    /// About how big a GIF export would be.
    fn gif_estimate(&self) -> String {
        let size = export::gif_size(&self.media, &self.project);
        let fps = self.project.export.gif_fps;
        let bytes =
            cf_core::video::gif::estimate_bytes(size, fps, self.project.sequence.duration());
        format!("≈ {}", cf_core::video::gif::format_size(bytes))
    }

    /// The play position (output ms).
    const fn position_now(&self) -> u64 {
        self.ui.position
    }

    /// Source time at output time `out`.
    fn source_time(&self, out: u64) -> u64 {
        self.project.sequence.source_at(out)
    }

    fn say(&mut self, text: impl Into<String>) {
        self.ui.status = Some((text.into(), Instant::now()));
        self.window.request_redraw();
    }
}

/// Copies decoded BGRA into `slot`'s texture, making a new one when the size changed.
fn put(gpu: &Gpu, slot: &mut Option<(GpuImage, (u32, u32))>, pixels: &[u8], size: (u32, u32)) {
    if size.0 == 0 || pixels.len() < (size.0 * size.1 * 4) as usize {
        return;
    }
    if slot.as_ref().is_none_or(|(_, s)| *s != size) {
        match GpuImage::blank(gpu, size.0, size.1) {
            Ok(image) => *slot = Some((image, size)),
            Err(err) => {
                tracing::warn!("no texture for the video: {err}");
                return;
            }
        }
    }
    if let Some((image, _)) = slot
        && let Err(err) = image.update(pixels, size.0 as usize * 4)
    {
        tracing::warn!("could not show the video frame: {err}");
    }
}
