//! Recording audio with WASAPI: what the computer plays (loopback on the default output)
//! and microphones. Every source is delivered as 48 kHz stereo float samples (Windows
//! converts formats), in packets stamped on the `QueryPerformanceCounter` clock.

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, DEVICE_STATE_ACTIVE,
    IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    WAVEFORMATEX, eCapture, eConsole, eRender,
};
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::core::{HSTRING, PWSTR};

use crate::com;

/// Samples per second delivered.
pub const SAMPLE_RATE: u32 = 48_000;
/// Interleaved channels delivered.
pub const CHANNELS: u16 = 2;
/// WASAPI buffer: generous, so a busy moment never loses audio.
const BUFFER_100NS: i64 = 5_000_000;

/// Where audio comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// What the default output device plays.
    System,
    /// A microphone: this device id, or the Windows default.
    Microphone(Option<String>),
}

/// An input device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// Stable id (for the settings).
    pub id: String,
    /// Name shown to the user.
    pub name: String,
}

/// A running capture stream.
#[derive(Debug)]
pub struct AudioCapture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
}

/// Samples captured together.
#[derive(Debug, Clone, PartialEq)]
pub struct Packet {
    /// When the first sample was captured, in 100 ns units of `QueryPerformanceCounter`.
    pub time: i64,
    /// Interleaved stereo samples.
    pub samples: Vec<f32>,
}

impl AudioCapture {
    /// Opens and starts `source`.
    ///
    /// # Errors
    /// When the device is missing or can't be opened (e.g. microphone access is off in
    /// Windows' privacy settings).
    pub fn open(source: &Source) -> windows::core::Result<Self> {
        com::keep_mta()?;
        let device = device(source)?;
        let format = WAVEFORMATEX {
            wFormatTag: u16::try_from(WAVE_FORMAT_IEEE_FLOAT).unwrap_or(3),
            nChannels: CHANNELS,
            nSamplesPerSec: SAMPLE_RATE,
            nAvgBytesPerSec: SAMPLE_RATE * u32::from(CHANNELS) * 4,
            nBlockAlign: CHANNELS * 4,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        let mut flags =
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if *source == Source::System {
            flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
        }
        // SAFETY: the device is valid; `format` outlives Initialize, which copies it.
        let (client, capture) = unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                BUFFER_100NS,
                0,
                &raw const format,
                None,
            )?;
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            (client, capture)
        };
        Ok(Self { client, capture })
    }

    /// Appends every packet waiting to `out`.
    ///
    /// # Errors
    /// When the device went away (unplugged, default changed); open it again.
    pub fn read(&mut self, out: &mut Vec<Packet>) -> windows::core::Result<()> {
        // SAFETY: the buffer returned by GetBuffer holds `frames` frames of the format set
        // in `open` and is read before ReleaseBuffer hands it back.
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let mut data = std::ptr::null_mut();
                let (mut frames, mut flags, mut qpc) = (0_u32, 0_u32, 0_u64);
                self.capture.GetBuffer(
                    &raw mut data,
                    &raw mut frames,
                    &raw mut flags,
                    None,
                    Some(&raw mut qpc),
                )?;
                let count = frames as usize * usize::from(CHANNELS);
                let silent = flags & u32::try_from(AUDCLNT_BUFFERFLAGS_SILENT.0).unwrap_or(2) != 0;
                let samples = if silent || data.is_null() {
                    vec![0.0; count]
                } else {
                    std::slice::from_raw_parts(data, count * 4)
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|b| f32::from_ne_bytes(*b))
                        .collect()
                };
                self.capture.ReleaseBuffer(frames)?;
                out.push(Packet {
                    time: i64::try_from(qpc).unwrap_or(0),
                    samples,
                });
            }
        }
        Ok(())
    }
}

impl Drop for AudioCapture {
    fn drop(&mut self) {
        // SAFETY: stopping a started client; harmless if it already stopped.
        let _ = unsafe { self.client.Stop() };
    }
}

fn enumerator() -> windows::core::Result<IMMDeviceEnumerator> {
    // SAFETY: creating the system device enumerator has no preconditions.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn device(source: &Source) -> windows::core::Result<IMMDevice> {
    let devices = enumerator()?;
    // SAFETY: plain queries on a valid enumerator; the id string lives for the call.
    unsafe {
        match source {
            Source::System => devices.GetDefaultAudioEndpoint(eRender, eConsole),
            Source::Microphone(Some(id)) => devices
                .GetDevice(&HSTRING::from(id.as_str()))
                .or_else(|_| devices.GetDefaultAudioEndpoint(eCapture, eConsole)),
            Source::Microphone(None) => devices.GetDefaultAudioEndpoint(eCapture, eConsole),
        }
    }
}

/// The connected microphones.
///
/// # Errors
/// When Windows can't list audio devices.
pub fn microphones() -> windows::core::Result<Vec<Device>> {
    com::keep_mta()?;
    // SAFETY: plain queries on valid COM objects; returned strings are copied and freed.
    unsafe {
        let collection = enumerator()?.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        let mut list = Vec::new();
        for index in 0..collection.GetCount()? {
            let device = collection.Item(index)?;
            let id = take_string(device.GetId()?);
            let name = device
                .OpenPropertyStore(STGM_READ)
                .and_then(|store| store.GetValue(&PKEY_Device_FriendlyName))
                .map_or_else(|_| id.clone(), |value| value.to_string());
            list.push(Device { id, name });
        }
        Ok(list)
    }
}

/// Copies and frees a COM-allocated string.
unsafe fn take_string(text: PWSTR) -> String {
    // SAFETY: `text` is a valid, NUL-terminated string allocated by COM; freed once.
    unsafe {
        let copy = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast()));
        copy
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    #[ignore = "needs audio devices"]
    fn system_audio_opens_and_reads() {
        let mut capture = AudioCapture::open(&Source::System).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let mut packets = Vec::new();
        capture.read(&mut packets).unwrap();
        assert!(packets.iter().all(|p| p.samples.len() % 2 == 0));
        let _ = microphones().unwrap();
    }
}
