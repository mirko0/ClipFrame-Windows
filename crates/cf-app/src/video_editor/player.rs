//! Playback: a clock in output time and a thread that plays the mixed sound from the same
//! moment. The picture follows the clock; the sound keeps its own pace (it starts within
//! the output's buffer, about 200 ms), which is close enough for editing.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cf_core::video::audio::{CHANNELS, SAMPLE_RATE};
use cf_core::video::{AudioMix, Sequence};
use cf_platform::audio_out::AudioOutput;

use super::mixer::{CHUNK_FRAMES, Mixer};

enum Command {
    Play {
        from: u64,
        sequence: Sequence,
        mix: AudioMix,
    },
    Stop,
}

/// The play position and the sound thread.
pub struct Player {
    /// When playing: the moment it started and the output time it started from.
    playing: Option<(Instant, u64)>,
    /// The position while stopped.
    position: u64,
    duration: u64,
    sound: Option<(Sender<Command>, JoinHandle<()>)>,
}

impl Player {
    /// A stopped player for a video `duration` ms long; `dir` holds its sound tracks.
    pub fn new(dir: PathBuf, duration: u64, has_sound: bool) -> Self {
        let sound = has_sound
            .then(|| {
                let (tx, rx) = mpsc::channel();
                std::thread::Builder::new()
                    .name("video-sound".into())
                    .spawn(move || play_sound(&dir, &rx))
                    .inspect_err(|err| tracing::warn!("no sound thread: {err}"))
                    .ok()
                    .map(|thread| (tx, thread))
            })
            .flatten();
        Self {
            playing: None,
            position: 0,
            duration,
            sound,
        }
    }

    /// The edited video's length changed (a cut or speed change).
    pub fn set_duration(&mut self, duration: u64) {
        self.duration = duration;
        self.position = self.position.min(duration);
    }

    pub const fn is_playing(&self) -> bool {
        self.playing.is_some()
    }

    /// Output time now (ms); stops at the end.
    pub fn position(&mut self) -> u64 {
        let Some((started, from)) = self.playing else {
            return self.position;
        };
        let now = from + u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        if now >= self.duration {
            self.pause();
            self.position = self.duration;
        }
        now.min(self.duration)
    }

    /// Plays from the current position (from the start when at the end).
    pub fn play(&mut self, sequence: &Sequence, mix: &AudioMix) {
        let mut from = self.position();
        if from + 50 >= self.duration {
            from = 0;
        }
        self.playing = Some((Instant::now(), from));
        self.send(Command::Play {
            from,
            sequence: sequence.clone(),
            mix: *mix,
        });
    }

    pub fn pause(&mut self) {
        if let Some((started, from)) = self.playing.take() {
            let at = from + u64::try_from(started.elapsed().as_millis()).unwrap_or(0);
            self.position = at.min(self.duration);
            self.send(Command::Stop);
        }
    }

    /// Moves to output time `ms` (playback, if on, goes on from there).
    pub fn seek(&mut self, ms: u64, sequence: &Sequence, mix: &AudioMix) {
        let playing = self.is_playing();
        self.pause();
        self.position = ms.min(self.duration);
        if playing {
            self.play(sequence, mix);
        }
    }

    /// When the picture should next change while playing (about 60 times a second).
    pub fn next_frame(&self) -> Option<Instant> {
        self.playing
            .map(|_| Instant::now() + Duration::from_millis(16))
    }

    fn send(&self, command: Command) {
        if let Some((tx, _)) = &self.sound {
            let _ = tx.send(command);
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some((tx, thread)) = self.sound.take() {
            drop(tx);
            let _ = thread.join();
        }
    }
}

/// The sound thread: waits for Play, then keeps the output's buffer filled until Stop.
fn play_sound(dir: &std::path::Path, commands: &Receiver<Command>) {
    let mut output: Option<AudioOutput> = None;
    let mut mixer: Option<Mixer> = None;
    let mut chunk = Vec::with_capacity(CHUNK_FRAMES * CHANNELS);
    loop {
        let command = if mixer.is_some() {
            match commands.try_recv() {
                Ok(command) => Some(command),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => break,
            }
        } else {
            match commands.recv() {
                Ok(command) => Some(command),
                Err(_) => break,
            }
        };
        if let Some(command) = command {
            mixer = apply(command, dir, &mut output);
        }
        if let (Some(m), Some(out)) = (mixer.as_mut(), output.as_mut())
            && !feed(m, out, &mut chunk)
        {
            mixer = None;
        }
        if mixer.is_some() {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Starts or stops the sound; returns the mixer to play from.
fn apply(
    command: Command,
    dir: &std::path::Path,
    output: &mut Option<AudioOutput>,
) -> Option<Mixer> {
    match command {
        Command::Play {
            from,
            sequence,
            mix,
        } => {
            if output.is_none() {
                *output = open_output();
            }
            if let Some(out) = output.as_mut() {
                let _ = out.reset();
            }
            Mixer::open(dir, sequence, mix).map(|mut m| {
                m.seek(from);
                m
            })
        }
        Command::Stop => {
            if let Some(out) = output.as_mut() {
                let _ = out.stop();
                let _ = out.reset();
            }
            None
        }
    }
}

fn open_output() -> Option<AudioOutput> {
    let channels = u16::try_from(CHANNELS).unwrap_or(2);
    AudioOutput::open(SAMPLE_RATE, channels)
        .inspect_err(|err| tracing::warn!("no sound output: {err}"))
        .ok()
}

/// Tops up the output's buffer; `false` once the video's sound has ended.
fn feed(mixer: &mut Mixer, out: &mut AudioOutput, chunk: &mut Vec<f32>) -> bool {
    let mut more = true;
    while out.free_frames().unwrap_or(0) >= CHUNK_FRAMES {
        chunk.clear();
        if !mixer.next(chunk) {
            more = false;
            break;
        }
        if out.write(chunk).is_err() {
            return false;
        }
    }
    let _ = out.start();
    more
}
