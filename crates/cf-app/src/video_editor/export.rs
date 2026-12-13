//! Export: renders every output frame through the compositor (the same drawing as the
//! preview) and encodes it to MP4 with the mixed audio, or to an animated GIF. Runs on its
//! own thread with its own GPU device; the editor watches [`Progress`].

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use anyhow::Context as _;
use cf_core::video::gif::{self, GifWriter};
use cf_core::video::{Project, audio, frame_times, layout};
use cf_render::video::{AudioSpec, Container, Mp4Writer, VideoDevice, VideoSpec};
use cf_render::{Gpu, GpuImage, Offscreen, RectF};

use super::compose::{self, Frames, Scene};
use super::frames::Stream;
use super::media::Media;
use super::mixer::Mixer;
use crate::capture::Waker;

/// 100 ns units per millisecond.
const TICKS_PER_MS: i64 = 10_000;
/// Audio is written this far ahead of the video (ms), as the recorder does.
const AUDIO_LEAD_MS: u64 = 100;
/// Frame rate when the timeline doesn't say.
const DEFAULT_FPS: u32 = 30;

/// What to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Mp4,
    Gif,
}

impl Format {
    /// File extension.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Gif => "gif",
        }
    }
}

/// One export.
#[derive(Debug, Clone)]
pub struct ExportJob {
    pub media: Media,
    pub project: Project,
    pub format: Format,
    /// The finished file (replaced if it exists).
    pub out: PathBuf,
}

/// How far an export got, and the way to stop it.
#[derive(Debug, Default)]
pub struct Progress {
    /// 0–1000.
    per_mille: AtomicU32,
    cancel: AtomicBool,
}

impl Progress {
    /// Done so far, 0–1.
    #[allow(clippy::cast_precision_loss)] // 0–1000
    pub fn fraction(&self) -> f32 {
        self.per_mille.load(Ordering::Relaxed) as f32 / 1000.0
    }

    /// Asks the export to stop (it deletes its partial file).
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Records `done` of `total`; true when it moved by at least a percent.
    fn set(&self, done: u64, total: u64) -> bool {
        let value = u32::try_from(done * 1000 / total.max(1))
            .unwrap_or(1000)
            .min(1000);
        let old = self.per_mille.swap(value, Ordering::Relaxed);
        value / 10 != old / 10
    }
}

type Outcome = Arc<Mutex<Option<anyhow::Result<PathBuf>>>>;

/// An export running in the background.
pub struct Export {
    pub progress: Arc<Progress>,
    /// Filled by the thread before its last `notify`, so the wake always finds it.
    outcome: Outcome,
    thread: Option<JoinHandle<()>>,
}

impl Export {
    /// Starts `job` on its own thread; `notify` runs at every percent and when it ends.
    ///
    /// # Errors
    /// When the thread can't be started.
    pub fn start(job: ExportJob, notify: Waker) -> std::io::Result<Self> {
        let progress = Arc::new(Progress::default());
        let outcome: Outcome = Arc::default();
        let (shared, slot) = (Arc::clone(&progress), Arc::clone(&outcome));
        let thread = std::thread::Builder::new()
            .name("video-export".into())
            .spawn(move || {
                let tick = || notify();
                let result = run_with(&job, &shared, &tick);
                if let Err(err) = &result {
                    tracing::warn!("export ended: {err:#}");
                }
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(result);
                }
                notify();
            })?;
        Ok(Self {
            progress,
            outcome,
            thread: Some(thread),
        })
    }

    /// The outcome, once the export has finished (then `None` again).
    pub fn take_result(&mut self) -> Option<anyhow::Result<PathBuf>> {
        let thread = self.thread.as_ref()?;
        let result = self.outcome.lock().ok().and_then(|mut slot| slot.take());
        let result = match result {
            Some(result) => result,
            None if thread.is_finished() => Err(anyhow::anyhow!("the export thread panicked")),
            None => return None,
        };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join(); // it is past its last line
        }
        Some(result)
    }

    pub fn is_running(&self) -> bool {
        let pending = self.outcome.lock().is_ok_and(|slot| slot.is_none());
        pending && self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }
}

impl Drop for Export {
    fn drop(&mut self) {
        self.progress.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Runs `job` here, blocking until the file is written.
///
/// # Errors
/// When rendering or encoding fails, or the export was cancelled.
pub fn run(job: &ExportJob, progress: &Progress) -> anyhow::Result<PathBuf> {
    run_with(job, progress, &|| {})
}

/// Where an export goes by default: next to the recording's MP4 in the captures folder
/// (`<captures>\.clipframe\<stem>.cfrec` → `<captures>\<stem>.<ext>`), under a free name.
pub fn default_output(media: &Media, format: Format) -> PathBuf {
    let captures = media
        .dir
        .parent()
        .and_then(Path::parent)
        .unwrap_or(&media.dir);
    let name = format!("{}.{}", media.name(), format.extension());
    let first = captures.join(&name);
    if !first.exists() {
        return first;
    }
    let edited = format!("{} (edited).{}", media.name(), format.extension());
    cf_core::output::unique_path(captures, &edited, Path::exists)
}

fn run_with(job: &ExportJob, progress: &Progress, tick: &dyn Fn()) -> anyhow::Result<PathBuf> {
    let partial = partial_path(&job.out, job.format);
    let result = match job.format {
        Format::Mp4 => write_mp4(job, &partial, progress, tick),
        Format::Gif => write_gif(job, &partial, progress, tick),
    };
    let finished = result.and_then(|()| {
        std::fs::rename(&partial, &job.out).with_context(|| format!("saving {}", job.out.display()))
    });
    if let Err(err) = finished {
        let _ = std::fs::remove_file(&partial);
        return Err(err);
    }
    tracing::info!(path = %job.out.display(), "export finished");
    Ok(job.out.clone())
}

/// A temporary name beside `out` with the same extension (Media Foundation picks the
/// container from it).
fn partial_path(out: &Path, format: Format) -> PathBuf {
    let stem = out
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    out.with_file_name(format!("{stem}.partial.{}", format.extension()))
}

/// Draws output frames: decodes the source videos, uploads them and composites.
struct Renderer {
    gpu: Gpu,
    offscreen: Offscreen,
    size: (u32, u32),
    screen: Stream,
    webcam: Option<Stream>,
    screen_image: Option<(GpuImage, (u32, u32))>,
    webcam_image: Option<(GpuImage, (u32, u32))>,
    pixels: Vec<u8>,
}

impl Renderer {
    fn new(media: &Media, size: (u32, u32)) -> anyhow::Result<Self> {
        let gpu = Gpu::new().context("initialising the GPU for export")?;
        let offscreen = Offscreen::new(&gpu, size)?;
        let webcam = media.webcam.as_deref().and_then(|path| {
            Stream::open(path)
                .inspect_err(|err| tracing::warn!("exporting without the webcam: {err:#}"))
                .ok()
        });
        Ok(Self {
            screen: Stream::open(&media.screen())?,
            webcam,
            gpu,
            offscreen,
            size,
            screen_image: None,
            webcam_image: None,
            pixels: Vec::new(),
        })
    }

    /// The output frame at source time `source_ms` (premultiplied BGRA, `width * 4` rows).
    #[allow(clippy::cast_precision_loss)] // pixel sizes
    fn render(&mut self, job: &ExportJob, source_ms: u64) -> anyhow::Result<&[u8]> {
        // The size is read first: `frame_at` borrows the stream. A frame whose size changed
        // on the way (rare: a new media type) is skipped by `upload`.
        let size = self.screen.size();
        if let Some(pixels) = self.screen.frame_at(source_ms)? {
            upload(&self.gpu, &mut self.screen_image, pixels, size)?;
        }
        if let Some(stream) = self.webcam.as_mut() {
            let size = stream.size();
            if let Ok(Some(pixels)) = stream.frame_at(source_ms) {
                upload(&self.gpu, &mut self.webcam_image, pixels, size)?;
            }
        }
        let (screen, _) = self
            .screen_image
            .as_ref()
            .context("the screen video has no frames")?;
        let scene = Scene {
            project: &job.project,
            timeline: &job.media.timeline,
            video: job.media.video,
            annotations: true,
        };
        let frames = Frames {
            screen,
            webcam: self
                .webcam_image
                .as_ref()
                .map(|(image, size)| (image, *size)),
        };
        let into = RectF::new(0.0, 0.0, self.size.0 as f32, self.size.1 as f32);
        self.offscreen.render(
            &self.gpu,
            |canvas| compose::paint(canvas, &scene, &frames, source_ms, into),
            &mut self.pixels,
        )?;
        Ok(&self.pixels)
    }
}

/// Copies a decoded frame into `slot`, recreating the image when the size changed.
fn upload(
    gpu: &Gpu,
    slot: &mut Option<(GpuImage, (u32, u32))>,
    pixels: &[u8],
    size: (u32, u32),
) -> anyhow::Result<()> {
    if pixels.len() != size.0 as usize * size.1 as usize * 4 {
        return Ok(());
    }
    if slot.as_ref().is_none_or(|(_, known)| *known != size) {
        *slot = Some((GpuImage::blank(gpu, size.0, size.1)?, size));
    }
    if let Some((image, _)) = slot {
        image.update(pixels, size.0 as usize * 4)?;
    }
    Ok(())
}

/// Encoded size of an MP4 export.
pub fn mp4_size(media: &Media, project: &Project) -> (u32, u32) {
    let canvas = layout::canvas_size(media.video, &project.frame);
    layout::output_size(canvas, project.export.preset)
}

/// Pixel size of a GIF export.
pub fn gif_size(media: &Media, project: &Project) -> (u16, u16) {
    let canvas = layout::canvas_size(media.video, &project.frame);
    gif::gif_size(canvas, project.export.gif_width)
}

fn write_mp4(
    job: &ExportJob,
    path: &Path,
    progress: &Progress,
    tick: &dyn Fn(),
) -> anyhow::Result<()> {
    let size = mp4_size(&job.media, &job.project);
    let fps = match job.media.timeline.fps {
        0 => DEFAULT_FPS,
        fps => fps,
    };
    let mut renderer = Renderer::new(&job.media, size)?;
    let mut mixer = Mixer::open(
        &job.media.dir,
        job.project.sequence.clone(),
        job.project.audio,
    );
    let device = VideoDevice::new().context("creating the export device")?;
    let spec = VideoSpec {
        width: size.0,
        height: size.1,
        fps,
        bitrate: layout::export_bitrate(size, fps, job.project.export.preset),
        hevc: false,
    };
    let audio_spec = mixer.as_ref().map(|_| AudioSpec {
        sample_rate: audio::SAMPLE_RATE,
        channels: 2,
    });
    let mut writer = Mp4Writer::create(path, Some((&device, spec)), audio_spec, Container::Plain)
        .context("starting the encoder")?;
    let duration = job.project.sequence.duration();
    let mut sound = Sound::default();
    for t in frame_times(duration, fps) {
        anyhow::ensure!(!progress.cancelled(), "export cancelled");
        let source = job.project.sequence.source_at(t);
        let pixels = renderer.render(job, source)?;
        writer.write_pixels(pixels, size.0 as usize * 4, ms_to_ticks(t))?;
        if let Some(mixer) = mixer.as_mut() {
            sound.write_until(mixer, &mut writer, t + AUDIO_LEAD_MS)?;
        }
        if progress.set(t, duration) {
            tick();
        }
    }
    if let Some(mixer) = mixer.as_mut() {
        sound.write_until(mixer, &mut writer, duration)?;
    }
    writer.finish().context("finishing the MP4")?;
    Ok(())
}

/// Buffers for writing mixed audio.
#[derive(Default)]
struct Sound {
    mixed: Vec<f32>,
    samples: Vec<i16>,
}

impl Sound {
    /// Writes mixed audio until the mixer has reached `until_ms` (or the video ended).
    fn write_until(
        &mut self,
        mixer: &mut Mixer,
        writer: &mut Mp4Writer,
        until_ms: u64,
    ) -> anyhow::Result<()> {
        while mixer.position_ms() <= until_ms {
            let start = mixer.position_ms();
            self.mixed.clear();
            if !mixer.next(&mut self.mixed) {
                break;
            }
            audio::to_i16(&self.mixed, &mut self.samples);
            writer.write_audio(&self.samples, ms_to_ticks(start))?;
        }
        Ok(())
    }
}

fn write_gif(
    job: &ExportJob,
    path: &Path,
    progress: &Progress,
    tick: &dyn Fn(),
) -> anyhow::Result<()> {
    let (width, height) = gif_size(&job.media, &job.project);
    let fps = job.project.export.gif_fps.max(1);
    let mut renderer = Renderer::new(&job.media, (u32::from(width), u32::from(height)))?;
    let file = File::create(path).with_context(|| format!("creating {}", path.display()))?;
    let mut gif = GifWriter::new(BufWriter::new(file), width, height)?;
    let duration = job.project.sequence.duration();
    let times: Vec<u64> = frame_times(duration, fps).collect();
    for (i, &t) in times.iter().enumerate() {
        anyhow::ensure!(!progress.cancelled(), "export cancelled");
        let next = times.get(i + 1).copied().unwrap_or(duration.max(t + 1));
        let delay = u32::try_from(next - t).unwrap_or(u32::MAX);
        let source = job.project.sequence.source_at(t);
        gif.push(renderer.render(job, source)?, delay)?;
        if progress.set(t, duration) {
            tick();
        }
    }
    gif.finish()?;
    Ok(())
}

fn ms_to_ticks(ms: u64) -> i64 {
    i64::try_from(ms).unwrap_or(i64::MAX / TICKS_PER_MS) * TICKS_PER_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_files_keep_the_extension() {
        let out = Path::new(r"C:\v\Clip 1.mp4");
        assert_eq!(
            partial_path(out, Format::Mp4),
            Path::new(r"C:\v\Clip 1.partial.mp4")
        );
        assert_eq!(
            partial_path(Path::new(r"C:\v\a.gif"), Format::Gif),
            Path::new(r"C:\v\a.partial.gif")
        );
    }

    #[test]
    fn progress_reports_each_percent() {
        let progress = Progress::default();
        assert!(!progress.set(1, 1000));
        assert!(progress.set(10, 1000));
        assert!(!progress.set(15, 1000));
        assert!((progress.fraction() - 0.015).abs() < 1e-6);
        progress.cancel();
        assert!(progress.cancelled());
    }
}
