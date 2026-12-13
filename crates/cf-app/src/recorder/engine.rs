//! The recording thread: pulls frames from Windows.Graphics.Capture, keeps those the frame
//! rate allows and encodes them. It warms up (device, capture, encoder) during the
//! countdown, so recording starts the moment it ends.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::Context as _;
use cf_core::record::{FramePacer, RecordClock};
use cf_render::video::{
    CaptureSource, CapturedFrame, Container, Crop, Mp4Writer, ScreenCapture, VideoDevice,
    VideoSpec, now_100ns,
};

/// How long one wait for a frame may take (keeps stop/pause responsive).
const POLL: Duration = Duration::from_millis(15);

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

    fn clock(&self) -> Option<RecordClock> {
        self.clock
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn stopped(&self) -> bool {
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
            let result = record(&job, &control);
            if let Err(err) = &result {
                tracing::error!("recording failed: {err:#}");
            }
            done();
            result
        })
}

fn record(job: &Job, control: &Control) -> anyhow::Result<()> {
    let device = VideoDevice::new().context("creating the recording device")?;
    let mut capture =
        ScreenCapture::start(&device, CaptureSource::Monitor(job.monitor), job.cursor)
            .context("starting screen capture")?;
    let mut writer = Mp4Writer::create(
        &job.file,
        Some((&device, job.video)),
        None,
        Container::Fragmented,
    )
    .context("starting the encoder")?;
    let crop = Crop {
        x: job.crop.0,
        y: job.crop.1,
    };
    let mut latest: Option<CapturedFrame> = None;
    while !control.go.load(Ordering::Acquire) {
        if control.stopped() {
            return Ok(()); // cancelled during the countdown
        }
        if let Some(frame) = capture.next_frame(POLL)? {
            latest = Some(frame);
        }
    }
    let mut pacer = FramePacer::new(job.video.fps);
    if let Some(frame) = &latest {
        pacer.take(0);
        writer.write_frame(frame, crop, 0)?;
    }
    let mut frames = 0_u64;
    while !control.stopped() {
        let arrived = capture.next_frame(POLL)?;
        let Some(clock) = control.clock() else {
            continue;
        };
        if let Some(frame) = arrived {
            if let Some(position) = clock.position(frame.time).filter(|&p| pacer.take(p)) {
                writer.write_frame(&frame, crop, position)?;
                frames += 1;
            }
            latest = Some(frame);
        } else if let (Some(frame), Some(position)) = (&latest, clock.position(now_100ns()))
            && pacer.repeat(position)
        {
            writer.write_frame(frame, crop, position)?;
        }
    }
    writer.finish().context("finishing the video file")?;
    tracing::info!(frames, file = %job.file.display(), "recording finished");
    Ok(())
}
