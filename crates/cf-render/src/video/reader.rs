//! Decodes video files for the editor: BGRA frames and 48 kHz stereo float audio, through
//! Media Foundation's source reader (which inserts the decoders and converters).

use std::path::Path;

use windows::Win32::Media::MediaFoundation::{
    IMFMediaType, IMFSample, IMFSourceReader, MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
    MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS,
    MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_MINIMUM_DISPLAY_APERTURE,
    MF_MT_SUBTYPE, MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MFAudioFormat_Float, MFCreateMediaType,
    MFMediaType_Audio,
};
use windows::core::GUID;

use super::device::start_media;
use super::pixels::{self, Area, Layout};
use super::source::{self, FIRST_AUDIO, FIRST_VIDEO};
use crate::GpuError;

/// The audio format [`AudioReader`] produces.
const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: u32 = 2;
/// Bytes per interleaved stereo f32 frame.
const BLOCK: u32 = CHANNELS * 4;

/// Decodes the first video stream of a file to BGRA frames in system memory.
#[derive(Debug)]
pub struct VideoReader {
    reader: IMFSourceReader,
    layout: Layout,
    duration: i64,
}

/// Decodes the first audio stream of a file to 48 kHz stereo f32.
#[derive(Debug)]
pub struct AudioReader {
    reader: IMFSourceReader,
    duration: i64,
}

// SAFETY: source readers are free-threaded Media Foundation objects, created in the
// process-wide MTA kept alive by `device::start_media`; every method that uses one takes
// `&mut self`, so it is never used from two threads at once.
unsafe impl Send for VideoReader {}
// SAFETY: as above.
unsafe impl Send for AudioReader {}

impl VideoReader {
    /// Opens `path` and selects its first video stream, decoded to BGRA.
    ///
    /// # Errors
    /// [`GpuError`] when the file can't be read or has no decodable video.
    pub fn open(path: &Path) -> Result<Self, GpuError> {
        start_media()?;
        let reader = match open_video(path, MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING) {
            Ok(reader) => reader,
            Err(err) => {
                tracing::debug!("advanced video processing refused ({}); retrying", err.0);
                open_video(path, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING)?
            }
        };
        let layout = video_layout(&reader)?;
        Ok(Self {
            duration: source::duration(&reader),
            reader,
            layout,
        })
    }

    /// Display size in pixels (the minimum display aperture when the stream has one: H.264
    /// 1080p decodes as 1920×1088 with a 1080-row aperture).
    pub fn size(&self) -> (u32, u32) {
        self.layout.size()
    }

    /// Length in 100 ns units, 0 when unknown.
    pub fn duration(&self) -> i64 {
        self.duration
    }

    /// Moves to `time` (100 ns units): the next [`VideoReader::read`] returns a frame at or
    /// before it (decoding restarts at the previous keyframe, so callers skip ahead).
    ///
    /// # Errors
    /// [`GpuError`] when the file can't seek.
    pub fn seek(&mut self, time: i64) -> Result<(), GpuError> {
        source::seek(&self.reader, time)
    }

    /// Decodes the next frame into `out` (top-down BGRA of [`VideoReader::size`], `width * 4`
    /// bytes per row, alpha 255) and returns its presentation time; `None` at the end.
    ///
    /// # Errors
    /// [`GpuError`] when decoding fails.
    pub fn read(&mut self, out: &mut Vec<u8>) -> Result<Option<i64>, GpuError> {
        loop {
            let read = source::next(&self.reader, FIRST_VIDEO)?;
            if read.type_changed {
                self.layout = video_layout(&self.reader)?;
            }
            if read.end {
                return Ok(None);
            }
            // No sample: a gap (stream tick); read on.
            if let Some(sample) = read.sample {
                pixels::copy_sample(&sample, &self.layout, out)?;
                return Ok(Some(read.time));
            }
        }
    }
}

impl AudioReader {
    /// Opens `path` (an .m4a, or an .mp4's audio) and selects its first audio stream,
    /// decoded and resampled to interleaved 48 kHz stereo f32.
    ///
    /// # Errors
    /// [`GpuError`] when the file can't be read or has no decodable audio.
    pub fn open(path: &Path) -> Result<Self, GpuError> {
        start_media()?;
        let reader = source::open_file(path, &source::attributes(&[])?)?;
        source::select_only(&reader, FIRST_AUDIO)?;
        // SAFETY: a valid media type for the reader's audio stream.
        unsafe { reader.SetCurrentMediaType(FIRST_AUDIO, None, &float_stereo()?)? };
        Ok(Self {
            duration: source::duration(&reader),
            reader,
        })
    }

    /// Length in 100 ns units, 0 when unknown.
    pub fn duration(&self) -> i64 {
        self.duration
    }

    /// Moves to `time` (100 ns units).
    ///
    /// # Errors
    /// [`GpuError`] when the file can't seek.
    pub fn seek(&mut self, time: i64) -> Result<(), GpuError> {
        source::seek(&self.reader, time)
    }

    /// Appends the next decoded chunk (interleaved stereo) to `out` and returns its start
    /// time; `None` at the end of the stream.
    ///
    /// # Errors
    /// [`GpuError`] when decoding fails.
    pub fn read(&mut self, out: &mut Vec<f32>) -> Result<Option<i64>, GpuError> {
        loop {
            let read = source::next(&self.reader, FIRST_AUDIO)?;
            if read.end {
                return Ok(None);
            }
            if let Some(sample) = read.sample {
                append_floats(&sample, out)?;
                return Ok(Some(read.time));
            }
        }
    }
}

/// A reader for `path` with only the first video stream selected, set to RGB32 output.
fn open_video(path: &Path, processing: GUID) -> Result<IMFSourceReader, GpuError> {
    let reader = source::open_file(path, &source::attributes(&[(processing, 1)])?)?;
    source::select_only(&reader, FIRST_VIDEO)?;
    // SAFETY: a valid media type for the reader's video stream.
    unsafe { reader.SetCurrentMediaType(FIRST_VIDEO, None, &source::rgb32()?)? };
    Ok(reader)
}

/// The decoded frame layout, cropped to the display area: the output type's aperture,
/// else the file's (native) aperture, else the smaller of the output and native sizes.
fn video_layout(reader: &IMFSourceReader) -> Result<Layout, GpuError> {
    // SAFETY: plain getters on a valid reader.
    let (current, native) = unsafe {
        (
            reader.GetCurrentMediaType(FIRST_VIDEO)?,
            reader.GetNativeMediaType(FIRST_VIDEO, 0).ok(),
        )
    };
    let layout = Layout::of(&current)?;
    let area = aperture(&current)
        .or_else(|| native.as_ref().and_then(aperture))
        .or_else(|| {
            let (width, height) = pixels::frame_size(native.as_ref()?).ok()?;
            Some(Area {
                left: 0,
                top: 0,
                width,
                height,
            })
        });
    Ok(area.map_or(layout, |area| layout.with_area(area)))
}

/// `MF_MT_MINIMUM_DISPLAY_APERTURE` of `ty`, if set.
fn aperture(ty: &IMFMediaType) -> Option<Area> {
    let mut blob = [0u8; 16];
    let mut size = 0u32;
    // SAFETY: the blob is written within its length; the key is a constant.
    unsafe {
        ty.GetBlob(
            &MF_MT_MINIMUM_DISPLAY_APERTURE,
            &mut blob,
            Some(&raw mut size),
        )
        .ok()?;
    }
    if size as usize != blob.len() {
        return None;
    }
    parse_aperture(&blob)
}

/// Reads an `MFVideoArea` (offsets as 16.16 fixed point, size as two `i32`s), ignoring the
/// fractional offsets; `None` when empty or negative.
fn parse_aperture(blob: &[u8; 16]) -> Option<Area> {
    let i16_at = |at: usize| i16::from_ne_bytes([blob[at], blob[at + 1]]);
    let i32_at =
        |at: usize| i32::from_ne_bytes([blob[at], blob[at + 1], blob[at + 2], blob[at + 3]]);
    let area = Area {
        left: u32::try_from(i16_at(2)).ok()?,
        top: u32::try_from(i16_at(6)).ok()?,
        width: u32::try_from(i32_at(8)).ok()?,
        height: u32::try_from(i32_at(12)).ok()?,
    };
    (area.width > 0 && area.height > 0).then_some(area)
}

fn float_stereo() -> Result<IMFMediaType, GpuError> {
    // SAFETY: creating an empty media type has no preconditions; the setters get pointers
    // to constants.
    unsafe {
        let ty = MFCreateMediaType()?;
        ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        ty.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
        ty.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, SAMPLE_RATE)?;
        ty.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, CHANNELS)?;
        ty.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32)?;
        ty.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, BLOCK)?;
        ty.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, SAMPLE_RATE * BLOCK)?;
        Ok(ty)
    }
}

/// Appends the f32 samples of `sample` to `out`.
fn append_floats(sample: &IMFSample, out: &mut Vec<f32>) -> Result<(), GpuError> {
    // SAFETY: plain call on a valid sample.
    let buffer = unsafe { sample.ConvertToContiguousBuffer()? };
    let mut data = std::ptr::null_mut();
    let mut length = 0u32;
    // SAFETY: valid out-pointers; the buffer is unlocked below.
    unsafe { buffer.Lock(&raw mut data, None, Some(&raw mut length))? };
    if !data.is_null() {
        // SAFETY: a locked buffer's `length` bytes from `data` are readable until the unlock.
        let bytes = unsafe { std::slice::from_raw_parts(data.cast_const(), length as usize) };
        out.extend(
            bytes
                .chunks_exact(4)
                .map(|b| <[u8; 4]>::try_from(b).map_or(0.0, f32::from_ne_bytes)),
        );
    }
    // SAFETY: paired with the successful Lock above.
    unsafe { buffer.Unlock()? };
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::super::{Container, Mp4Writer, VideoDevice, VideoSpec};
    use super::*;

    fn blob(left: i16, top: i16, width: i32, height: i32) -> [u8; 16] {
        let mut blob = [0u8; 16];
        blob[2..4].copy_from_slice(&left.to_ne_bytes());
        blob[6..8].copy_from_slice(&top.to_ne_bytes());
        blob[8..12].copy_from_slice(&width.to_ne_bytes());
        blob[12..16].copy_from_slice(&height.to_ne_bytes());
        blob
    }

    #[test]
    fn parse_aperture_reads_offsets_and_size() {
        let area = parse_aperture(&blob(0, 4, 1920, 1080)).unwrap();
        assert_eq!(
            area,
            Area {
                left: 0,
                top: 4,
                width: 1920,
                height: 1080
            }
        );
    }

    #[test]
    fn parse_aperture_rejects_empty_or_negative_areas() {
        assert_eq!(parse_aperture(&blob(0, 0, 0, 1080)), None);
        assert_eq!(parse_aperture(&blob(-2, 0, 1920, 1080)), None);
    }

    /// Writes a second of solid colours with `write_pixels`, then decodes it back.
    #[test]
    #[ignore = "needs Windows Media Foundation and a GPU"]
    fn decodes_what_the_writer_encoded() {
        let path = std::env::temp_dir().join("cf-reader-test.mp4");
        let device = VideoDevice::new().unwrap();
        let spec = VideoSpec {
            width: 320,
            height: 240,
            fps: 30,
            bitrate: 1_000_000,
            hevc: false,
        };
        let mut writer =
            Mp4Writer::create(&path, Some((&device, spec)), None, Container::Plain).unwrap();
        let mut pixels = vec![0u8; 320 * 240 * 4];
        for i in 0u8..30 {
            for pixel in pixels.chunks_exact_mut(4) {
                pixel.copy_from_slice(&[i * 8, 0, 255 - i * 8, 255]);
            }
            let time = i64::from(i) * 10_000_000 / 30;
            writer.write_pixels(&pixels, 320 * 4, time).unwrap();
        }
        writer.finish().unwrap();

        let mut reader = VideoReader::open(&path).unwrap();
        assert_eq!(reader.size(), (320, 240));
        assert!(reader.duration() > 0);
        let mut frame = Vec::new();
        let mut frames = 0;
        while reader.read(&mut frame).unwrap().is_some() {
            assert_eq!(frame.len(), 320 * 240 * 4);
            frames += 1;
        }
        assert!(frames > 20, "only {frames} frames decoded");
        reader.seek(0).unwrap();
        assert!(reader.read(&mut frame).unwrap().is_some());
    }
}
