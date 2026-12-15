//! Playing audio with WASAPI in shared mode on the default output device. Windows converts
//! the caller's rate and channel count to the device's mix format, and the device clock
//! ([`AudioOutput::played_frames`]) tells video playback where the audio really is.

use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient, IAudioClock, IAudioRenderClient,
    IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};

use crate::com;

/// Requested device buffer: 200 ms, in 100 ns units.
const BUFFER_100NS: i64 = 2_000_000;
/// Bytes per sample (32-bit float).
const SAMPLE_BYTES: usize = 4;

/// Plays interleaved f32 samples. Windows converts the rate/channels to the device's mix
/// format (`AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY`),
/// no event callback (the caller polls [`AudioOutput::free_frames`]).
#[derive(Debug)]
pub struct AudioOutput {
    client: IAudioClient,
    render: IAudioRenderClient,
    clock: IAudioClock,
    buffer_frames: u32,
    sample_rate: u32,
    channels: u16,
    /// Frames handed to the device since the last reset.
    written: u64,
}

// SAFETY: the WASAPI objects are created in the process-wide multithreaded apartment
// (`open` calls `com::keep_mta`, which every thread without its own COM init joins), and
// WASAPI's client interfaces are free-threaded, so they may be used from whichever thread
// owns the `AudioOutput`. The struct is not `Sync`: calls never overlap.
unsafe impl Send for AudioOutput {}

impl AudioOutput {
    /// Opens the default output for `sample_rate` Hz × `channels` float samples with a
    /// ~200 ms buffer. Playback starts with [`AudioOutput::start`].
    ///
    /// # Errors
    /// `E_INVALIDARG` for a zero rate or channel count; otherwise when there is no output
    /// device or it can't be opened.
    pub fn open(sample_rate: u32, channels: u16) -> windows::core::Result<Self> {
        if sample_rate == 0 || channels == 0 {
            return Err(E_INVALIDARG.into());
        }
        com::keep_mta()?;
        let format = float_format(sample_rate, channels);
        let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        // SAFETY: plain calls on valid COM objects; `format` outlives Initialize, which
        // copies it.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                BUFFER_100NS,
                0,
                &raw const format,
                None,
            )?;
            Ok(Self {
                render: client.GetService()?,
                clock: client.GetService()?,
                buffer_frames: client.GetBufferSize()?,
                client,
                sample_rate,
                channels,
                written: 0,
            })
        }
    }

    /// Frames that can be written now (buffer size minus padding).
    ///
    /// # Errors
    /// When the device went away (unplugged, default changed); open it again.
    pub fn free_frames(&self) -> windows::core::Result<usize> {
        // SAFETY: plain query on an initialised client.
        let padding = unsafe { self.client.GetCurrentPadding()? };
        Ok(self.buffer_frames.saturating_sub(padding) as usize)
    }

    /// Writes as many whole frames of `samples` (interleaved) as fit; returns the frames
    /// written.
    ///
    /// # Errors
    /// When the device went away (unplugged, default changed); open it again.
    pub fn write(&mut self, samples: &[f32]) -> windows::core::Result<usize> {
        let channels = usize::from(self.channels);
        let frames = self.free_frames()?.min(samples.len() / channels);
        let Ok(count) = u32::try_from(frames) else {
            return Err(E_INVALIDARG.into());
        };
        if count == 0 {
            return Ok(0);
        }
        let values = frames * channels;
        // SAFETY: GetBuffer returns room for `count` frames of the format set in `open`
        // (`channels` f32 samples each); exactly that many are copied before ReleaseBuffer
        // hands it back. The source has at least `values` samples.
        unsafe {
            let data = self.render.GetBuffer(count)?;
            std::ptr::copy_nonoverlapping(
                samples.as_ptr().cast::<u8>(),
                data,
                values * SAMPLE_BYTES,
            );
            self.render.ReleaseBuffer(count, 0)?;
        }
        self.written += u64::from(count);
        Ok(frames)
    }

    /// Starts (or resumes) playback.
    ///
    /// # Errors
    /// When the device went away.
    pub fn start(&self) -> windows::core::Result<()> {
        // SAFETY: plain call on an initialised client. Starting a running stream returns
        // AUDCLNT_E_NOT_STOPPED, which is treated as success.
        match unsafe { self.client.Start() } {
            Err(e) if e.code() == windows::Win32::Media::Audio::AUDCLNT_E_NOT_STOPPED => Ok(()),
            other => other,
        }
    }

    /// Pauses playback (queued audio stays).
    ///
    /// # Errors
    /// When the device went away.
    pub fn stop(&self) -> windows::core::Result<()> {
        // SAFETY: plain call on an initialised client; stopping a stopped stream is a no-op.
        unsafe { self.client.Stop() }
    }

    /// Stops and drops queued audio; the played position starts again at 0.
    ///
    /// # Errors
    /// When the device went away.
    pub fn reset(&mut self) -> windows::core::Result<()> {
        // SAFETY: plain calls on an initialised client; Reset needs a stopped stream.
        unsafe {
            self.client.Stop()?;
            self.client.Reset()?;
        }
        self.written = 0;
        Ok(())
    }

    /// Frames actually played since the last reset (from `IAudioClock::GetPosition`,
    /// converted to frames at the opened sample rate). This is the clock video follows.
    ///
    /// # Errors
    /// When the device went away.
    pub fn played_frames(&self) -> windows::core::Result<u64> {
        let mut position = 0_u64;
        // SAFETY: plain queries on an initialised clock; `position` is a valid out-pointer.
        let frequency = unsafe {
            self.clock.GetPosition(&raw mut position, None)?;
            self.clock.GetFrequency()?
        };
        Ok(position_to_frames(position, frequency, self.sample_rate).min(self.written))
    }
}

impl Drop for AudioOutput {
    fn drop(&mut self) {
        // SAFETY: stopping an initialised client; harmless if it is already stopped.
        let _ = unsafe { self.client.Stop() };
    }
}

/// The stream format: interleaved 32-bit IEEE float.
fn float_format(sample_rate: u32, channels: u16) -> WAVEFORMATEX {
    let block_align = channels.saturating_mul(4);
    WAVEFORMATEX {
        wFormatTag: u16::try_from(WAVE_FORMAT_IEEE_FLOAT).unwrap_or(3),
        nChannels: channels,
        nSamplesPerSec: sample_rate,
        nAvgBytesPerSec: sample_rate.saturating_mul(u32::from(block_align)),
        nBlockAlign: block_align,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

/// Converts an `IAudioClock` position (`frequency` units per second) to frames at
/// `sample_rate`.
fn position_to_frames(position: u64, frequency: u64, sample_rate: u32) -> u64 {
    if frequency == 0 {
        return 0;
    }
    let frames = u128::from(position) * u128::from(sample_rate) / u128::from(frequency);
    u64::try_from(frames).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn clock_position_converts_to_frames_at_the_stream_rate() {
        // A byte-based clock at 48 kHz stereo float: 384 000 bytes per second.
        assert_eq!(position_to_frames(384_000, 384_000, 48_000), 48_000);
        assert_eq!(position_to_frames(5, 10, 44_100), 22_050);
        assert_eq!(position_to_frames(123, 0, 48_000), 0);
    }

    #[test]
    #[ignore = "needs an audio output device"]
    fn default_output_opens_and_accepts_samples() {
        let mut output = AudioOutput::open(48_000, 2).unwrap();
        let written = output.write(&vec![0.0; 4_800]).unwrap();
        assert!(written > 0 && written <= 2_400);
        output.start().unwrap();
        output.stop().unwrap();
        output.reset().unwrap();
        assert_eq!(output.played_frames().unwrap(), 0);
    }
}
