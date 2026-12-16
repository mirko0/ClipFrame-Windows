//! Writes MP4 (or audio-only M4A) files with Media Foundation's sink writer: H.264/HEVC
//! from GPU textures (hardware encoder when there is one) and AAC from 16-bit PCM.

use std::path::Path;

use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_CPU_ACCESS_READ,
    D3D11_MAP_READ, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
    ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Media::MediaFoundation::{
    IMF2DBuffer, IMFAttributes, IMFMediaBuffer, IMFSinkWriter,
    MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SINK_WRITER_D3D_MANAGER,
    MF_TRANSCODE_CONTAINERTYPE, MFCreateAttributes, MFCreateDXGISurfaceBuffer,
    MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL,
    MFTranscodeContainerType_FMPEG4, MFTranscodeContainerType_MPEG4,
};
use windows::core::{HSTRING, Interface as _};

use super::types::{self, AudioSpec, VideoSpec};
use super::{CapturedFrame, VideoDevice};
use crate::GpuError;

/// Textures frames are copied into before encoding; the encoder may still read older ones.
const RING: usize = 8;
/// 100 ns units per second.
const SECOND: i64 = 10_000_000;

/// Where a frame's pixels come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Crop {
    /// Left edge in the captured frame.
    pub x: u32,
    /// Top edge in the captured frame.
    pub y: u32,
}

/// An MP4 file being written.
#[derive(Debug)]
pub struct Mp4Writer {
    writer: IMFSinkWriter,
    video: Option<VideoStream>,
    audio: Option<(u32, AudioSpec)>,
}

#[derive(Debug)]
struct VideoStream {
    index: u32,
    spec: VideoSpec,
    device: VideoDevice,
    ring: Vec<ID3D11Texture2D>,
    next: usize,
    /// CPU copy for the software path (no D3D manager); `None` when frames stay on the GPU.
    staging: Option<ID3D11Texture2D>,
}

/// How the file is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    /// Fragmented MP4: playable even if writing stops abruptly.
    Fragmented,
    /// Plain MP4 (index at the end).
    Plain,
}

// SAFETY: the sink writer is free-threaded (created in the process-wide MTA, see
// `device::start_media`) and the textures belong to a multithread-protected device, so the
// writer may move to (and be locked by) another thread; it is never used concurrently
// without a lock because every method takes `&mut self`.
unsafe impl Send for Mp4Writer {}

impl Mp4Writer {
    /// Creates `path` with a video stream (frames from `device`) and/or an audio stream.
    /// Tries the GPU path first, then system-memory frames.
    ///
    /// # Errors
    /// [`GpuError`] when no encoder accepts the settings.
    pub fn create(
        path: &Path,
        video: Option<(&VideoDevice, VideoSpec)>,
        audio: Option<AudioSpec>,
        container: Container,
    ) -> Result<Self, GpuError> {
        let gpu = video.is_some_and(|(device, _)| device.hardware);
        let first = Self::open(path, video, audio, container, gpu);
        match first {
            Err(err) if gpu => {
                tracing::warn!(
                    "GPU frames not accepted by the encoder ({err}); using system memory"
                );
                Self::open(path, video, audio, container, false)
            }
            other => other,
        }
    }

    fn open(
        path: &Path,
        video: Option<(&VideoDevice, VideoSpec)>,
        audio: Option<AudioSpec>,
        container: Container,
        gpu: bool,
    ) -> Result<Self, GpuError> {
        let _ = std::fs::remove_file(path);
        let attributes = attributes(video.map(|(d, _)| d).filter(|_| gpu), container)?;
        // SAFETY: the URL and attributes are valid for the call.
        let writer = unsafe {
            MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, &attributes)?
        };
        let video = match video {
            Some((device, spec)) => Some(VideoStream::add(&writer, device, spec, gpu)?),
            None => None,
        };
        let audio = match audio {
            Some(spec) => Some((add_audio(&writer, spec)?, spec)),
            None => None,
        };
        // SAFETY: every stream has its input type.
        unsafe { writer.BeginWriting()? };
        tracing::info!(path = %path.display(), gpu, "recording file opened");
        Ok(Self {
            writer,
            video,
            audio,
        })
    }

    /// Whether video frames go to the encoder on the GPU. `false` means the slower
    /// system-memory path (no hardware encoder, or it refused GPU frames).
    pub fn frames_on_gpu(&self) -> bool {
        self.video.as_ref().is_some_and(|v| v.staging.is_none())
    }

    /// Encodes the part of `frame` at `crop` (the video size) at `time` (100 ns units).
    ///
    /// # Errors
    /// [`GpuError`] when copying or encoding fails.
    pub fn write_frame(
        &mut self,
        frame: &CapturedFrame,
        crop: Crop,
        time: i64,
    ) -> Result<(), GpuError> {
        let Some(video) = self.video.as_mut() else {
            return Ok(());
        };
        let texture = video.copy_in(frame, crop);
        video.write(&self.writer, &texture, time)
    }

    /// Encodes CPU pixels at `time` (100 ns units): `bgra` is top-down BGRA rows `stride`
    /// bytes apart, at least the video size (extra columns and rows are ignored).
    ///
    /// # Errors
    /// [`GpuError`] (`E_INVALIDARG`) when `bgra` is smaller than `stride * height` or
    /// `stride` is less than `width * 4`; [`GpuError`] when uploading or encoding fails.
    pub fn write_pixels(&mut self, bgra: &[u8], stride: usize, time: i64) -> Result<(), GpuError> {
        let Some(video) = self.video.as_mut() else {
            return Ok(());
        };
        let texture = video.upload(bgra, stride)?;
        video.write(&self.writer, &texture, time)
    }

    /// Encodes the most recent frame again at `time`, so a still screen keeps the file
    /// seekable and every stream moving.
    ///
    /// # Errors
    /// [`GpuError`] when encoding fails.
    pub fn repeat_frame(&mut self, time: i64) -> Result<(), GpuError> {
        let Some(video) = self.video.as_mut() else {
            return Ok(());
        };
        let last = video.ring[(video.next + RING - 1) % RING].clone();
        video.write(&self.writer, &last, time)
    }

    /// Encodes interleaved 16-bit samples starting at `time` (100 ns units).
    ///
    /// # Errors
    /// [`GpuError`] when encoding fails.
    pub fn write_audio(&mut self, samples: &[i16], time: i64) -> Result<(), GpuError> {
        let Some((index, spec)) = self.audio else {
            return Ok(());
        };
        if samples.is_empty() {
            return Ok(());
        }
        let bytes = bytemuck_i16(samples);
        let buffer = memory_buffer(&bytes)?;
        let frames = i64::try_from(samples.len() / usize::from(spec.channels)).unwrap_or(0);
        let duration = frames * SECOND / i64::from(spec.sample_rate);
        write_sample(&self.writer, index, &buffer, time, duration)
    }

    /// Flushes the encoders and closes the file.
    ///
    /// # Errors
    /// [`GpuError`] when the file can't be completed.
    pub fn finish(self) -> Result<(), GpuError> {
        // SAFETY: writing has begun; no sample is written after this.
        unsafe { self.writer.Finalize()? };
        Ok(())
    }
}

impl VideoStream {
    fn add(
        writer: &IMFSinkWriter,
        device: &VideoDevice,
        spec: VideoSpec,
        gpu: bool,
    ) -> Result<Self, GpuError> {
        // SAFETY: the media types are valid; the index comes from AddStream.
        let index = unsafe {
            let index = writer.AddStream(&types::video_out(&spec)?)?;
            writer.SetInputMediaType(index, &types::video_in(&spec)?, None)?;
            index
        };
        let bind =
            u32::try_from(D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0).unwrap_or(0);
        let ring = (0..RING)
            .map(|_| texture(device, &spec, D3D11_USAGE_DEFAULT.0, bind, 0))
            .collect::<Result<Vec<_>, _>>()?;
        let staging = if gpu {
            None
        } else {
            let read = u32::try_from(D3D11_CPU_ACCESS_READ.0).unwrap_or(0);
            Some(texture(device, &spec, D3D11_USAGE_STAGING.0, 0, read)?)
        };
        Ok(Self {
            index,
            spec,
            device: device.clone(),
            ring,
            next: 0,
            staging,
        })
    }

    /// Copies the cropped frame into the next ring texture and returns it.
    fn copy_in(&mut self, frame: &CapturedFrame, crop: Crop) -> ID3D11Texture2D {
        let target = self.ring[self.next].clone();
        self.next = (self.next + 1) % RING;
        let right = (crop.x + self.spec.width).min(frame.size.0);
        let bottom = (crop.y + self.spec.height).min(frame.size.1);
        if right <= crop.x || bottom <= crop.y {
            return target;
        }
        let area = D3D11_BOX {
            left: crop.x,
            top: crop.y,
            front: 0,
            right,
            bottom,
            back: 1,
        };
        // SAFETY: both textures belong to this device and have the same format; the box lies
        // inside the source and fits the target, which is exactly the video size.
        unsafe {
            self.device.context.CopySubresourceRegion(
                &target,
                0,
                0,
                0,
                0,
                &frame.texture,
                0,
                Some(&raw const area),
            );
        }
        target
    }

    /// Uploads CPU pixels into the next ring texture and returns it.
    fn upload(&mut self, bgra: &[u8], stride: usize) -> Result<ID3D11Texture2D, GpuError> {
        let row = self.spec.width as usize * 4;
        let fits = stride >= row
            && stride
                .checked_mul(self.spec.height as usize)
                .is_some_and(|needed| bgra.len() >= needed);
        let pitch = u32::try_from(stride)
            .ok()
            .filter(|_| fits)
            .ok_or_else(|| GpuError(E_INVALIDARG.into()))?;
        let target = self.ring[self.next].clone();
        self.next = (self.next + 1) % RING;
        // SAFETY: the target is a default-usage texture of exactly the video size; `bgra`
        // holds `height` rows of at least `width * 4` bytes, `pitch` apart (checked above).
        unsafe {
            self.device
                .context
                .UpdateSubresource(&target, 0, None, bgra.as_ptr().cast(), pitch, 0);
        }
        Ok(target)
    }

    fn write(
        &self,
        writer: &IMFSinkWriter,
        texture: &ID3D11Texture2D,
        time: i64,
    ) -> Result<(), GpuError> {
        let buffer = match &self.staging {
            None => surface_buffer(texture)?,
            Some(staging) => self.read_back(texture, staging)?,
        };
        let duration = SECOND / i64::from(self.spec.fps.max(1));
        write_sample(writer, self.index, &buffer, time, duration)
    }

    /// The software path: the frame's pixels in a system-memory buffer.
    fn read_back(
        &self,
        texture: &ID3D11Texture2D,
        staging: &ID3D11Texture2D,
    ) -> Result<IMFMediaBuffer, GpuError> {
        let row = (self.spec.width * 4) as usize;
        let height = self.spec.height as usize;
        let mut pixels = vec![0u8; row * height];
        // SAFETY: same-size textures on one device; the mapping is read within its pitch
        // and height, then released before returning.
        unsafe {
            self.device.context.CopyResource(staging, texture);
            let mut mapped =
                windows::Win32::Graphics::Direct3D11::D3D11_MAPPED_SUBRESOURCE::default();
            self.device
                .context
                .Map(staging, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped))?;
            let source = mapped.pData.cast::<u8>();
            for (y, line) in pixels.chunks_exact_mut(row).enumerate() {
                std::ptr::copy_nonoverlapping(
                    source.add(y * mapped.RowPitch as usize),
                    line.as_mut_ptr(),
                    row,
                );
            }
            self.device.context.Unmap(staging, 0);
        }
        memory_buffer(&pixels)
    }
}

fn attributes(
    device: Option<&VideoDevice>,
    container: Container,
) -> Result<IMFAttributes, GpuError> {
    let mut attributes = None;
    // SAFETY: valid out-pointer; the setters get pointers to constants.
    unsafe {
        MFCreateAttributes(&raw mut attributes, 4)?;
        let attributes = attributes
            .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))?;
        attributes.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        let kind = match container {
            Container::Fragmented => MFTranscodeContainerType_FMPEG4,
            Container::Plain => MFTranscodeContainerType_MPEG4,
        };
        attributes.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &raw const kind)?;
        if let Some(device) = device {
            attributes.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, &device.manager)?;
        }
        Ok(attributes)
    }
}

fn add_audio(writer: &IMFSinkWriter, spec: AudioSpec) -> Result<u32, GpuError> {
    // SAFETY: the media types are valid; the index comes from AddStream.
    unsafe {
        let index = writer.AddStream(&types::audio_out(spec)?)?;
        writer.SetInputMediaType(index, &types::audio_in(spec)?, None)?;
        Ok(index)
    }
}

fn texture(
    device: &VideoDevice,
    spec: &VideoSpec,
    usage: i32,
    bind: u32,
    cpu: u32,
) -> Result<ID3D11Texture2D, GpuError> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: spec.width,
        Height: spec.height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: windows::Win32::Graphics::Direct3D11::D3D11_USAGE(usage),
        BindFlags: bind,
        CPUAccessFlags: cpu,
        MiscFlags: 0,
    };
    let mut texture = None;
    // SAFETY: `desc` is fully initialised and the out-pointer is valid.
    unsafe {
        device
            .d3d
            .CreateTexture2D(&raw const desc, None, Some(&raw mut texture))?;
    }
    texture.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER).into())
}

fn surface_buffer(texture: &ID3D11Texture2D) -> Result<IMFMediaBuffer, GpuError> {
    // SAFETY: `texture` is a valid 2D texture; subresource 0 exists.
    unsafe {
        let buffer = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, texture, 0, false)?;
        let length = buffer.cast::<IMF2DBuffer>()?.GetContiguousLength()?;
        buffer.SetCurrentLength(length)?;
        Ok(buffer)
    }
}

fn memory_buffer(bytes: &[u8]) -> Result<IMFMediaBuffer, GpuError> {
    let length =
        u32::try_from(bytes.len()).map_err(|_| windows::core::Error::from(E_INVALIDARG))?;
    // SAFETY: the buffer holds `length` bytes; the locked pointer is written within that
    // length and unlocked before returning.
    unsafe {
        let buffer = MFCreateMemoryBuffer(length)?;
        let mut data = std::ptr::null_mut();
        buffer.Lock(&raw mut data, None, None)?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
        buffer.Unlock()?;
        buffer.SetCurrentLength(length)?;
        Ok(buffer)
    }
}

fn write_sample(
    writer: &IMFSinkWriter,
    index: u32,
    buffer: &IMFMediaBuffer,
    time: i64,
    duration: i64,
) -> Result<(), GpuError> {
    // SAFETY: a new sample holding a valid buffer, written to a stream that exists.
    unsafe {
        let sample = MFCreateSample()?;
        sample.AddBuffer(buffer)?;
        sample.SetSampleTime(time)?;
        sample.SetSampleDuration(duration)?;
        writer.WriteSample(index, &sample)?;
    }
    Ok(())
}

fn bytemuck_i16(samples: &[i16]) -> Vec<u8> {
    samples.iter().flat_map(|s| s.to_le_bytes()).collect()
}
