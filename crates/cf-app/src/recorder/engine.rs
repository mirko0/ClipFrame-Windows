//! The recording thread: pulls frames from Windows.Graphics.Capture, keeps those the frame
//! rate allows and encodes them. It warms up (device, capture, encoder) during the
//! countdown, so recording starts the moment it ends.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use super::audio::{AudioJob, Toggles};
use anyhow::Context as _;
use cf_core::record::{FramePacer, RecordClock};
use cf_render::video::{
    AudioSpec, CaptureSource, CapturedFrame, Container, Crop, Mp4Writer, ScreenCapture,
    VideoDevice, VideoSpec, now_100ns,
};

/// How long one wait for a frame may take (keeps stop/pause responsive).
const POLL: Duration = Duration::from_millis(15);
/// The most frames per second without a hardware encoder.
const SOFTWARE_FPS: u32 = 30;

/// What to record and how.
#[derive(Debug, Clone)]
pub struct Job {
    /// The monitor's `HMONITOR` value.
    pub monitor: isize,
    /// Where the recorded area starts on the monitor.
    pub crop: (u32, u32),
    /// The video settings (size of the recorded area).
    pub video: VideoSpec,
    /// Draw the pointer.
    pub cursor: bool,
    /// The file to write.
    pub file: PathBuf,
    /// Sound to record; `None` for a silent video.
    pub audio: Option<AudioSettings>,
}

/// Sound settings of a recording.
#[derive(Debug, Clone)]
pub struct AudioSettings {
    pub toggles: Arc<Toggles>,
    pub mic_device: Option<String>,
    /// Where the separate track files go.
    pub folder: PathBuf,
}

/// Shared between the recorder window and the recording thread.
#[derive(Debug, Default)]
pub struct Control {
    go: AtomicBool,
    stop: AtomicBool,
    clock: Mutex<Option<RecordClock>>,
}

impl Control {
    /// Ends the countdown: recording time starts now.
    pub fn go(&self) {
        *self.clock.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(RecordClock::new(now_100ns()));
        self.go.store(true, Ordering::Release);
    }

    /// Asks the thread to finish the file and exit.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    /// Pauses or resumes; returns whether it is paused now.
    pub fn toggle_pause(&self) -> bool {
        let mut clock = self.clock.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(clock) = clock.as_mut() else {
            return false;
        };
        let now = now_100ns();
        if clock.is_paused() {
            clock.resume(now);
        } else {
            clock.pause(now);
        }
        clock.is_paused()
    }

    /// Recorded time so far, and whether it is paused.
    pub fn elapsed(&self) -> (Duration, bool) {
        let clock = self.clock.lock().unwrap_or_else(PoisonError::into_inner);
        clock.as_ref().map_or((Duration::ZERO, false), |c| {
            let ticks = u64::try_from(c.elapsed(now_100ns())).unwrap_or(0);
            (Duration::from_nanos(ticks * 100), c.is_paused())
        })
    }

    /// Where `time` falls in the recording; `None` before it starts or while paused.
    pub fn position(&self, time: i64) -> Option<i64> {
        self.clock
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()?
            .position(time)
    }

    /// Recorded time so far, in milliseconds.
    pub fn now_ms(&self) -> u64 {
        u64::try_from(self.elapsed().0.as_millis()).unwrap_or(u64::MAX)
    }

    /// Where the recording was paused, in milliseconds of the recording.
    pub fn pauses_ms(&self) -> Vec<u64> {
        let clock = self.clock.lock().unwrap_or_else(PoisonError::into_inner);
        clock.as_ref().map_or_else(Vec::new, |c| {
            c.pause_positions()
                .into_iter()
                .map(cf_core::record::collect::ticks_to_ms)
                .collect()
        })
    }

    /// Whether the recording was asked to stop.
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
}

/// Starts the recording thread; `done` runs when it ends (successfully or not).
pub fn spawn(
    job: Job,
    control: Arc<Control>,
    done: impl FnOnce() + Send + 'static,
) -> std::io::Result<JoinHandle<anyhow::Result<()>>> {
    std::thread::Builder::new()
        .name("recorder".into())
        .spawn(move || {
            let result = record(job, &control);
            if let Err(err) = &result {
                tracing::error!("recording failed: {err:#}");
            }
            done();
            result
        })
}

fn record(job: Job, control: &Arc<Control>) -> anyhow::Result<()> {
    let device = VideoDevice::new().context("creating the recording device")?;
    let mut capture =
        ScreenCapture::start(&device, CaptureSource::Monitor(job.monitor), job.cursor)
            .context("starting screen capture")?;
    let audio_spec = job.audio.as_ref().map(|_| super::audio::SPEC);
    let writer = open_writer(&job, &device, audio_spec)?;
    let fps = paced_fps(job.video.fps, writer.frames_on_gpu());
    let writer = Arc::new(Mutex::new(writer));
    let WarmUp::Go(latest) = warm_up(&mut capture, control)? else {
        return Ok(()); // cancelled during the countdown
    };
    let audio = match job.audio {
        Some(settings) => Some(start_audio(settings, &writer, control)?),
        None => None,
    };
    let video = Video {
        crop: Crop {
            x: job.crop.0,
            y: job.crop.1,
        },
        pacer: FramePacer::new(fps),
        writer: &writer,
    };
    let result = video.run(&mut capture, control, latest);
    control.stop();
    if let Some(audio) = audio
        && audio.join().is_err()
    {
        tracing::error!("the audio thread panicked");
    }
    result?;
    let writer = Arc::try_unwrap(writer)
        .map_err(|_| anyhow::anyhow!("the video file is still in use"))?
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    writer.finish().context("finishing the video file")?;
    tracing::info!(file = %job.file.display(), "recording finished");
    Ok(())
}

/// Opens the video file; HEVC falls back to H.264 when this PC can't encode it.
fn open_writer(
    job: &Job,
    device: &VideoDevice,
    audio: Option<AudioSpec>,
) -> anyhow::Result<Mp4Writer> {
    let open = |video| {
        Mp4Writer::create(
            &job.file,
            Some((device, video)),
            audio,
            Container::Fragmented,
        )
    };
    match open(job.video) {
        Err(err) if job.video.hevc => {
            tracing::warn!("no HEVC encoder ({err}); recording H.264");
            open(VideoSpec {
                hevc: false,
                ..job.video
            })
        }
        other => other,
    }
    .context("starting the encoder")
}

/// Frames per second to keep: at most 30 when frames take the slower system-memory path
/// (no hardware encoder), so the encoder keeps up.
fn paced_fps(chosen: u32, on_gpu: bool) -> u32 {
    if on_gpu || chosen <= SOFTWARE_FPS {
        return chosen;
    }
    tracing::info!(
        chosen,
        "no hardware encoder; recording at {SOFTWARE_FPS} fps"
    );
    SOFTWARE_FPS
}

/// How the countdown ended.
enum WarmUp {
    /// Recording starts; the newest frame so far, if the screen sent one.
    Go(Option<CapturedFrame>),
    Cancelled,
}

/// Keeps the newest frame until the countdown ends.
fn warm_up(capture: &mut ScreenCapture, control: &Control) -> anyhow::Result<WarmUp> {
    let mut latest = None;
    while !control.go.load(Ordering::Acquire) {
        if control.stopped() {
            return Ok(WarmUp::Cancelled);
        }
        if let Some(frame) = capture.next_frame(POLL)? {
            latest = Some(frame);
        }
    }
    Ok(WarmUp::Go(latest))
}

fn start_audio(
    settings: AudioSettings,
    writer: &Arc<Mutex<Mp4Writer>>,
    control: &Arc<Control>,
) -> std::io::Result<JoinHandle<()>> {
    let job = AudioJob {
        toggles: settings.toggles,
        mic_device: settings.mic_device,
        folder: settings.folder,
        mixed: Arc::clone(writer),
    };
    super::audio::spawn(job, Arc::clone(control))
}

struct Video<'a> {
    crop: Crop,
    pacer: FramePacer,
    writer: &'a Mutex<Mp4Writer>,
}

impl Video<'_> {
    fn write(&self, frame: &CapturedFrame, position: i64) -> anyhow::Result<()> {
        let mut writer = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(writer.write_frame(frame, self.crop, position)?)
    }

    /// Encodes frames until stopped.
    fn run(
        mut self,
        capture: &mut ScreenCapture,
        control: &Control,
        mut latest: Option<CapturedFrame>,
    ) -> anyhow::Result<()> {
        if let Some(frame) = &latest {
            self.pacer.take(0);
            self.write(frame, 0)?;
        }
        let mut frames = 0_u64;
        while !control.stopped() {
            match capture.next_frame(POLL)? {
                Some(frame) => {
                    frames += u64::from(self.offer(&frame, control)?);
                    latest = Some(frame);
                }
                None => self.keep_alive(latest.as_ref(), control)?,
            }
        }
        tracing::info!(frames, "video finished");
        Ok(())
    }

    /// Encodes a new frame if the frame rate allows; returns whether it did.
    fn offer(&mut self, frame: &CapturedFrame, control: &Control) -> anyhow::Result<bool> {
        let Some(position) = control.position(frame.time).filter(|&p| self.pacer.take(p)) else {
            return Ok(false);
        };
        self.write(frame, position)?;
        Ok(true)
    }

    /// Repeats the last frame on a still screen.
    fn keep_alive(
        &mut self,
        latest: Option<&CapturedFrame>,
        control: &Control,
    ) -> anyhow::Result<()> {
        if let (Some(frame), Some(position)) = (latest, control.position(now_100ns()))
            && self.pacer.repeat(position)
        {
            self.write(frame, position)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn software_encoding_keeps_at_most_thirty_frames() {
        assert_eq!(paced_fps(60, true), 60);
        assert_eq!(paced_fps(60, false), 30);
        assert_eq!(paced_fps(30, false), 30);
    }
}
