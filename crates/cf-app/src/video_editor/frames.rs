//! Decoded video frames: a [`Stream`] finds the frame showing at a time (reading on when
//! playing forward, seeking otherwise), and a [`FrameSource`] runs the screen and webcam
//! streams on a worker thread for the editor, always decoding the newest wanted time.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use anyhow::Context as _;
use cf_render::video::VideoReader;

use crate::capture::Waker;

/// 100 ns units per millisecond.
const TICKS_PER_MS: i64 = 10_000;
/// A jump forward shorter than this reads on instead of seeking (seeking restarts at the
/// previous keyframe, so it costs about as much as reading this far).
const READ_ON_TICKS: i64 = 2 * 10_000_000;

/// One video file, read for frames at given times.
pub struct Stream {
    reader: VideoReader,
    size: (u32, u32),
    /// The frame showing now and its time.
    current: Option<(i64, Vec<u8>)>,
    /// The next frame, already decoded (its time is after the one asked for).
    ahead: Option<(i64, Vec<u8>)>,
    spare: Vec<u8>,
}

impl Stream {
    /// Opens a video file.
    ///
    /// # Errors
    /// When it can't be opened or decoded.
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let reader =
            VideoReader::open(path).with_context(|| format!("opening {}", path.display()))?;
        Ok(Self {
            size: reader.size(),
            reader,
            current: None,
            ahead: None,
            spare: Vec::new(),
        })
    }

    /// Frame size in pixels.
    pub const fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The frame showing at `ms` (top-down BGRA, `width * 4` bytes per row): the last one
    /// at or before it, or the first one when `ms` is before every frame.
    ///
    /// # Errors
    /// When decoding fails.
    pub fn frame_at(&mut self, ms: u64) -> anyhow::Result<Option<&[u8]>> {
        let t = i64::try_from(ms).unwrap_or(i64::MAX / TICKS_PER_MS) * TICKS_PER_MS;
        let reads_on = self
            .current
            .as_ref()
            .is_some_and(|(c, _)| t >= *c && t - *c < READ_ON_TICKS);
        if !reads_on {
            self.reader.seek(t)?;
            self.park();
        }
        loop {
            if self.ahead.is_none() {
                let mut buf = std::mem::take(&mut self.spare);
                match self.reader.read(&mut buf)? {
                    Some(time) => self.ahead = Some((time, buf)),
                    None => break,
                }
            }
            let due = self
                .ahead
                .as_ref()
                .is_some_and(|(time, _)| *time <= t || self.current.is_none());
            if !due {
                break;
            }
            if let Some(old) = std::mem::replace(&mut self.current, self.ahead.take()) {
                self.spare = old.1;
            }
            if self.reader.size() != self.size {
                self.size = self.reader.size();
            }
        }
        Ok(self.current.as_ref().map(|(_, pixels)| pixels.as_slice()))
    }

    /// Forgets decoded frames after a seek (keeping one buffer).
    fn park(&mut self) {
        let old = self.current.take().or_else(|| self.ahead.take());
        self.ahead = None;
        if let Some((_, buf)) = old {
            self.spare = buf;
        }
    }
}

/// The newest decoded pictures.
#[derive(Default)]
pub struct Decoded {
    /// Bumped for every new picture.
    pub serial: u64,
    /// Source time (ms) the pictures are for.
    pub t: u64,
    pub screen: Vec<u8>,
    pub screen_size: (u32, u32),
    pub webcam: Vec<u8>,
    pub webcam_size: (u32, u32),
}

/// The decoding worker of an editor.
pub struct FrameSource {
    want: Option<Sender<u64>>,
    pub decoded: Arc<Mutex<Decoded>>,
    thread: Option<JoinHandle<()>>,
}

impl FrameSource {
    /// Starts decoding `screen` (and `webcam`); `notify` runs when a frame is ready.
    ///
    /// # Errors
    /// When the screen video can't be opened.
    pub fn start(screen: &Path, webcam: Option<PathBuf>, notify: Waker) -> anyhow::Result<Self> {
        let (tx, rx) = mpsc::channel::<u64>();
        let decoded = Arc::new(Mutex::new(Decoded::default()));
        let shared = Arc::clone(&decoded);
        let screen = screen.to_path_buf();
        let thread = std::thread::Builder::new()
            .name("video-frames".into())
            .spawn(move || {
                if let Err(err) = decode(&screen, webcam.as_deref(), &rx, &shared, &notify) {
                    tracing::error!("video decoding stopped: {err:#}");
                }
            })?;
        Ok(Self {
            want: Some(tx),
            decoded,
            thread: Some(thread),
        })
    }

    /// Asks for the pictures at source time `ms` (only the newest request is decoded).
    pub fn want(&self, ms: u64) {
        if let Some(want) = &self.want {
            let _ = want.send(ms);
        }
    }

    /// The newest pictures.
    pub fn latest(&self) -> std::sync::MutexGuard<'_, Decoded> {
        self.decoded.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for FrameSource {
    fn drop(&mut self) {
        drop(self.want.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn decode(
    screen: &Path,
    webcam: Option<&Path>,
    want: &Receiver<u64>,
    shared: &Mutex<Decoded>,
    notify: &Waker,
) -> anyhow::Result<()> {
    let mut screen = Stream::open(screen)?;
    let mut webcam = webcam.and_then(|path| {
        Stream::open(path)
            .inspect_err(|err| tracing::warn!("no webcam video: {err:#}"))
            .ok()
    });
    while let Ok(mut t) = want.recv() {
        // Only the newest request matters.
        while let Ok(newer) = want.try_recv() {
            t = newer;
        }
        let Some(pixels) = screen.frame_at(t)? else {
            continue;
        };
        let mut out = shared.lock().unwrap_or_else(PoisonError::into_inner);
        out.screen.clear();
        out.screen.extend_from_slice(pixels);
        out.screen_size = screen.size();
        if let Some(stream) = webcam.as_mut()
            && let Ok(Some(pixels)) = stream.frame_at(t)
        {
            out.webcam.clear();
            out.webcam.extend_from_slice(pixels);
            out.webcam_size = stream.size();
        }
        out.t = t;
        out.serial += 1;
        drop(out);
        notify();
    }
    Ok(())
}
