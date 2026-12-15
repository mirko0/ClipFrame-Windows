//! Webcams through Media Foundation: listing them and reading BGRA frames.

use std::cmp::Reverse;

use windows::Win32::Foundation::E_POINTER;
use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFAttributes, IMFMediaSource, IMFMediaType, IMFSourceReader,
    MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, MF_E_NO_CAPTURE_DEVICES_AVAILABLE,
    MF_MT_FRAME_RATE, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MFCreateAttributes,
    MFCreateSourceReaderFromMediaSource, MFEnumDeviceSources,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::core::{GUID, PWSTR};

use super::device::start_media;
use super::pixels::{self, Layout};
use super::source::{self, FIRST_VIDEO};
use crate::GpuError;

/// The frame size a camera is opened at when it offers it.
const TARGET_PIXELS: u64 = 1280 * 720;
/// Frame rates below this (in millihertz) look choppy and are avoided.
const MIN_FPS_MILLI: u32 = 24_000;

/// A connected camera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Camera {
    /// Symbolic link (stable id for settings).
    pub id: String,
    /// Friendly name.
    pub name: String,
}

/// Lists the connected video capture devices.
///
/// # Errors
/// [`GpuError`] when Media Foundation can't enumerate devices.
pub fn cameras() -> Result<Vec<Camera>, GpuError> {
    start_media()?;
    let cameras = devices()?
        .iter()
        .filter_map(|device| match describe(device) {
            Ok(camera) => Some(camera),
            Err(err) => {
                tracing::warn!("camera without a name or id skipped: {}", err.0);
                None
            }
        })
        .collect();
    Ok(cameras)
}

/// A running camera.
#[derive(Debug)]
pub struct WebcamReader {
    reader: IMFSourceReader,
    source: IMFMediaSource,
    layout: Layout,
}

// SAFETY: the media source and source reader are free-threaded Media Foundation objects,
// created in the process-wide MTA kept alive by `device::start_media`; every method takes
// `&mut self` (or runs in `drop`), so they are never used from two threads at once.
unsafe impl Send for WebcamReader {}

impl WebcamReader {
    /// Opens camera `id` (`None` or not found: the first camera) at the native mode closest
    /// to 1280×720, preferring at least 24 fps, converted to BGRA.
    ///
    /// # Errors
    /// [`GpuError`] when there is no camera or it can't be started (e.g. in use).
    pub fn open(id: Option<&str>) -> Result<Self, GpuError> {
        start_media()?;
        let mut devices = devices()?;
        let index = id
            .and_then(|id| {
                devices.iter().position(|device| {
                    string(
                        device,
                        &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
                    )
                    .is_ok_and(|link| link == id)
                })
            })
            .unwrap_or(0);
        if index >= devices.len() {
            return Err(GpuError(MF_E_NO_CAPTURE_DEVICES_AVAILABLE.into()));
        }
        let device = devices.swap_remove(index);
        // SAFETY: activating a device returned by MFEnumDeviceSources.
        let source: IMFMediaSource = unsafe { device.ActivateObject()? };
        match configure(&source) {
            Ok((reader, layout)) => {
                let (width, height) = layout.size();
                tracing::info!(width, height, "camera opened");
                Ok(Self {
                    reader,
                    source,
                    layout,
                })
            }
            Err(err) => {
                // SAFETY: the source was activated above and is not used after this.
                let _ = unsafe { source.Shutdown() };
                Err(err)
            }
        }
    }

    /// Frame size in pixels.
    pub fn size(&self) -> (u32, u32) {
        self.layout.frame
    }

    /// Blocks for the next frame and replaces `out` with it as top-down BGRA (`width * 4`
    /// bytes per row, alpha 255). Returns when it arrived (`now_100ns` clock), or `None`
    /// when the stream ended or reported a gap.
    ///
    /// # Errors
    /// [`GpuError`] when the camera failed or was unplugged.
    pub fn read(&mut self, out: &mut Vec<u8>) -> Result<Option<i64>, GpuError> {
        let read = source::next(&self.reader, FIRST_VIDEO)?;
        let time = super::now_100ns();
        if read.type_changed {
            // SAFETY: plain getter on a valid reader.
            let current = unsafe { self.reader.GetCurrentMediaType(FIRST_VIDEO)? };
            self.layout = Layout::of(&current)?;
        }
        if read.end {
            return Ok(None);
        }
        let Some(sample) = read.sample else {
            return Ok(None);
        };
        pixels::copy_sample(&sample, &self.layout, out)?;
        Ok(Some(time))
    }
}

impl Drop for WebcamReader {
    fn drop(&mut self) {
        // SAFETY: the source belongs to this reader; shutting it down releases the camera
        // (the reader is released right after and never reads again).
        let _ = unsafe { self.source.Shutdown() };
    }
}

/// The video capture devices, each ready to activate.
fn devices() -> Result<Vec<IMFActivate>, GpuError> {
    let mut attributes: Option<IMFAttributes> = None;
    let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count = 0u32;
    // SAFETY: valid out-pointers; the setter gets pointers to constants.
    unsafe {
        MFCreateAttributes(&raw mut attributes, 1)?;
        let attributes = attributes.ok_or_else(|| windows::core::Error::from(E_POINTER))?;
        attributes.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
        MFEnumDeviceSources(&attributes, &raw mut list, &raw mut count)?;
    }
    if list.is_null() {
        return Ok(Vec::new());
    }
    // SAFETY: Media Foundation returned an array of `count` references; each is moved out
    // (and released when dropped), then the array itself is freed with CoTaskMemFree.
    let devices = unsafe {
        let devices = std::slice::from_raw_parts_mut(list, count as usize)
            .iter_mut()
            .filter_map(Option::take)
            .collect();
        CoTaskMemFree(Some(list.cast_const().cast()));
        devices
    };
    Ok(devices)
}

fn describe(device: &IMFActivate) -> Result<Camera, GpuError> {
    Ok(Camera {
        id: string(
            device,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
        )?,
        name: string(device, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)?,
    })
}

fn string(attributes: &IMFAttributes, key: &GUID) -> Result<String, GpuError> {
    let mut value = PWSTR::null();
    let mut length = 0u32;
    // SAFETY: valid out-pointers; the string is copied, then freed with CoTaskMemFree as
    // GetAllocatedString requires.
    unsafe {
        attributes.GetAllocatedString(key, &raw mut value, &raw mut length)?;
        let text = String::from_utf16_lossy(value.as_wide());
        CoTaskMemFree(Some(value.0.cast_const().cast()));
        Ok(text)
    }
}

/// Reader for `source` producing BGRA at the best native mode.
fn configure(source: &IMFMediaSource) -> Result<(IMFSourceReader, Layout), GpuError> {
    let attributes = source::attributes(&[(MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)])?;
    // SAFETY: the source and attributes are valid for the call.
    let reader = unsafe { MFCreateSourceReaderFromMediaSource(source, &attributes)? };
    source::select_only(&reader, FIRST_VIDEO)?;
    if let Some(native) = best_native(&reader) {
        // SAFETY: a native type of this stream, from the reader itself.
        if let Err(err) = unsafe { reader.SetCurrentMediaType(FIRST_VIDEO, None, &native) } {
            tracing::warn!("camera mode not accepted ({err}); using its default");
        }
    }
    let output = source::rgb32()?;
    // SAFETY: a valid media type for the reader's video stream; the getter is plain.
    let current = unsafe {
        reader.SetCurrentMediaType(FIRST_VIDEO, None, &output)?;
        reader.GetCurrentMediaType(FIRST_VIDEO)?
    };
    Ok((reader, Layout::of(&current)?))
}

/// The camera's native type closest to 720p (see [`best_mode`]).
fn best_native(reader: &IMFSourceReader) -> Option<IMFMediaType> {
    let mut types = Vec::new();
    let mut index = 0;
    // SAFETY: plain getter on a valid reader; it fails past the last type.
    while let Ok(ty) = unsafe { reader.GetNativeMediaType(FIRST_VIDEO, index) } {
        let mode = mode_of(&ty).unwrap_or_default();
        types.push((ty, mode));
        index += 1;
    }
    let modes: Vec<Mode> = types.iter().map(|(_, mode)| *mode).collect();
    let index = best_mode(&modes)?;
    let (ty, mode) = types.swap_remove(index);
    tracing::debug!(?mode, "camera mode chosen");
    Some(ty)
}

fn mode_of(ty: &IMFMediaType) -> Option<Mode> {
    let (width, height) = pixels::frame_size(ty).ok()?;
    // SAFETY: plain getter on a valid media type; the key is a constant.
    let (numerator, denominator) = pixels::unpack(unsafe { ty.GetUINT64(&MF_MT_FRAME_RATE) }.ok()?);
    let fps_milli = u64::from(numerator) * 1000 / u64::from(denominator.max(1));
    Some(Mode {
        width,
        height,
        fps_milli: u32::try_from(fps_milli).unwrap_or(u32::MAX),
    })
}

/// A camera's native frame size and rate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Mode {
    width: u32,
    height: u32,
    /// Frames per 1000 seconds.
    fps_milli: u32,
}

/// The mode to open: at least 24 fps if any is, then the pixel count closest to 1280×720,
/// then fewer pixels above it, then the higher frame rate (up to 60). Empty modes (unknown
/// size) are never chosen while another is available.
fn best_mode(modes: &[Mode]) -> Option<usize> {
    modes
        .iter()
        .enumerate()
        .min_by_key(|(_, mode)| {
            let pixels = u64::from(mode.width) * u64::from(mode.height);
            (
                pixels == 0,
                mode.fps_milli < MIN_FPS_MILLI,
                pixels.abs_diff(TARGET_PIXELS),
                pixels.saturating_sub(TARGET_PIXELS),
                Reverse(mode.fps_milli.min(60_000)),
            )
        })
        .map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn mode(width: u32, height: u32, fps: u32) -> Mode {
        Mode {
            width,
            height,
            fps_milli: fps * 1000,
        }
    }

    #[test]
    fn best_mode_picks_720p_over_larger_and_smaller() {
        let modes = [
            mode(640, 480, 30),
            mode(1920, 1080, 30),
            mode(1280, 720, 30),
        ];
        assert_eq!(best_mode(&modes), Some(2));
    }

    #[test]
    fn best_mode_prefers_smooth_frame_rates_over_size() {
        let modes = [mode(1280, 720, 10), mode(1920, 1080, 30)];
        assert_eq!(best_mode(&modes), Some(1));
    }

    #[test]
    fn best_mode_breaks_ties_toward_fewer_pixels_above_720p() {
        // Both are 230 400 pixels away from 1280×720.
        let modes = [mode(1280, 900, 30), mode(960, 720, 30)];
        assert_eq!(best_mode(&modes), Some(1));
    }

    #[test]
    fn best_mode_prefers_the_higher_rate_at_the_same_size() {
        let modes = [mode(1280, 720, 30), mode(1280, 720, 60)];
        assert_eq!(best_mode(&modes), Some(1));
    }

    #[test]
    fn best_mode_skips_unknown_sizes_and_handles_no_modes() {
        assert_eq!(best_mode(&[Mode::default(), mode(320, 240, 5)]), Some(1));
        assert_eq!(best_mode(&[]), None);
    }
}
