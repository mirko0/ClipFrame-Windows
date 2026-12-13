//! The audio thread: reads system sound and the microphone, keeps each in step with the
//! recording clock, writes each to its own track file (for the editor) and their mix to the
//! video's audio track. A muted source keeps recording silence; a source switched on
//! mid-recording joins at that moment.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cf_core::record::audio::{self, Aligner};
use cf_platform::audio::{AudioCapture, Packet, Source};
use cf_render::video::{AudioSpec, Container, Mp4Writer, now_100ns};

use super::engine::Control;

/// How often the sources are read.
const TICK: Duration = Duration::from_millis(10);
/// How long a silent source may lag before silence is filled in (covers device latency).
const LATENCY: i64 = 1_500_000;
/// Wait before reopening a device that failed.
const RETRY: Duration = Duration::from_secs(1);

/// The audio track format.
pub const SPEC: AudioSpec = AudioSpec {
    sample_rate: audio::SAMPLE_RATE,
    channels: 2,
};

/// Which sources are wanted; flipped by the recording bar.
#[derive(Debug)]
pub struct Toggles {
    pub system: AtomicBool,
    pub mic: AtomicBool,
}

/// What the audio thread needs.
pub struct AudioJob {
    pub toggles: Arc<Toggles>,
    pub mic_device: Option<String>,
    /// The project folder (track files go here).
    pub folder: PathBuf,
    /// The video file's writer, for the mixed track.
    pub mixed: Arc<Mutex<Mp4Writer>>,
}

struct Lane {
    name: &'static str,
    source: Source,
    capture: Option<AudioCapture>,
    retry_at: Instant,
    /// Set once the source was opened: it then takes part in the mix.
    aligner: Option<Aligner>,
    pending: Vec<f32>,
    file: Option<Mp4Writer>,
}

impl Lane {
    fn new(name: &'static str, source: Source) -> Self {
        Self {
            name,
            source,
            capture: None,
            retry_at: Instant::now(),
            aligner: None,
            pending: Vec::new(),
            file: None,
        }
    }

    /// Opens the device when wanted and due; joins the track at frame `now_frame`.
    fn ensure_open(&mut self, wanted: bool, folder: &std::path::Path, now_frame: u64) {
        if !wanted || self.capture.is_some() || Instant::now() < self.retry_at {
            return;
        }
        match AudioCapture::open(&self.source) {
            Ok(capture) => {
                tracing::info!(source = self.name, "audio source opened");
                self.capture = Some(capture);
                if self.aligner.is_none() {
                    self.aligner = Some(Aligner::starting_at(now_frame));
                    self.file = open_track(&folder.join(format!("{}.m4a", self.name)));
                }
            }
            Err(err) => {
                tracing::warn!(source = self.name, "could not open audio: {err}");
                self.retry_at = Instant::now() + RETRY;
            }
        }
    }

    /// Reads waiting packets and places them on the track (silence when `muted`).
    fn pull(&mut self, control: &Control, muted: bool) {
        let (Some(capture), Some(aligner)) = (self.capture.as_mut(), self.aligner.as_mut()) else {
            return;
        };
        let mut packets: Vec<Packet> = Vec::new();
        if let Err(err) = capture.read(&mut packets) {
            tracing::warn!(source = self.name, "audio device lost ({err}); reopening");
            self.capture = None;
            self.retry_at = Instant::now() + RETRY;
        }
        let mut added = Vec::new();
        for packet in packets {
            let Some(position) = control.position(packet.time) else {
                continue;
            };
            let frames = packet.samples.len() / audio::CHANNELS;
            let place = aligner.place(position, frames);
            added.resize(added.len() + place.pad * audio::CHANNELS, 0.0);
            let kept = &packet.samples[place.skip * audio::CHANNELS..];
            if muted {
                added.resize(added.len() + kept.len(), 0.0);
            } else {
                added.extend_from_slice(kept);
            }
        }
        self.push(&added);
    }

    /// Fills silence up to `position` when the source has been quiet.
    /// (Allowing for device latency, except at the `end`, when everything has come.)
    fn fill(&mut self, position: i64, end: bool) {
        let Some(aligner) = self.aligner.as_mut() else {
            return;
        };
        let frames = aligner.fill_to(if end { position } else { position - LATENCY });
        if frames > 0 {
            self.push(&vec![0.0; frames * audio::CHANNELS]);
        }
    }

    fn push(&mut self, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }
        if let (Some(file), Some(aligner)) = (self.file.as_mut(), self.aligner.as_ref()) {
            let frames = (samples.len() / audio::CHANNELS) as u64;
            let start = audio::position_of(aligner.written() - frames);
            if let Err(err) = file.write_audio(&audio::to_i16(samples), start) {
                tracing::warn!(source = self.name, "could not write the track: {err}");
                self.file = None;
            }
        }
        self.pending.extend_from_slice(samples);
    }

    fn finish(self) {
        if let Some(file) = self.file
            && let Err(err) = file.finish()
        {
            tracing::warn!(source = self.name, "could not finish the track: {err}");
        }
    }
}

fn open_track(path: &std::path::Path) -> Option<Mp4Writer> {
    Mp4Writer::create(path, None, Some(SPEC), Container::Fragmented)
        .inspect_err(|err| tracing::warn!("no separate track {}: {err}", path.display()))
        .ok()
}

/// Starts the audio thread; it runs until `control` is stopped.
pub fn spawn(job: AudioJob, control: Arc<Control>) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("recorder-audio".into())
        .spawn(move || run(&job, &control))
}

fn run(job: &AudioJob, control: &Control) {
    let mut lanes = [
        Lane::new("system", Source::System),
        Lane::new("mic", Source::Microphone(job.mic_device.clone())),
    ];
    let mut mixed_frames = 0_u64;
    loop {
        let stopping = control.stopped();
        let now = control.position(now_100ns());
        let wanted = [
            job.toggles.system.load(Ordering::Relaxed),
            job.toggles.mic.load(Ordering::Relaxed),
        ];
        for (lane, on) in lanes.iter_mut().zip(wanted) {
            lane.ensure_open(on, &job.folder, mixed_frames);
            lane.pull(control, !on);
            if let Some(position) = now {
                lane.fill(position, stopping);
            }
        }
        mixed_frames += mix(&mut lanes, &job.mixed, mixed_frames);
        if stopping {
            break;
        }
        std::thread::sleep(TICK);
    }
    for lane in lanes {
        lane.finish();
    }
    tracing::info!(frames = mixed_frames, "audio finished");
}

/// Mixes what every open source has in common and writes it at `at` (a frame index);
/// returns the frames written.
fn mix(lanes: &mut [Lane], writer: &Mutex<Mp4Writer>, at: u64) -> u64 {
    let open: Vec<&mut Lane> = lanes.iter_mut().filter(|l| l.aligner.is_some()).collect();
    let Some(count) = open
        .iter()
        .map(|l| l.pending.len())
        .min()
        .filter(|&n| n > 0)
    else {
        return 0;
    };
    let mut mixed = vec![0.0; count];
    for lane in open {
        audio::add_into(&mut mixed, &lane.pending[..count]);
        lane.pending.drain(..count);
    }
    let result = writer
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .write_audio(&audio::to_i16(&mixed), audio::position_of(at));
    if let Err(err) = result {
        tracing::warn!("could not write mixed audio: {err}");
    }
    (count / audio::CHANNELS) as u64
}
