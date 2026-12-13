//! Media Foundation media types for the recorder's streams.

use windows::Win32::Media::MediaFoundation::{
    IMFMediaType, MF_MT_ALL_SAMPLES_INDEPENDENT, MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
    MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS,
    MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE,
    MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE,
    MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MFAudioFormat_AAC, MFAudioFormat_PCM,
    MFCreateMediaType, MFMediaType_Audio, MFMediaType_Video, MFVideoFormat_H264,
    MFVideoFormat_H265, MFVideoFormat_RGB32, MFVideoInterlace_Progressive, eAVEncH264VProfile_High,
};

/// Video stream settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoSpec {
    /// Width in pixels (even).
    pub width: u32,
    /// Height in pixels (even).
    pub height: u32,
    /// Nominal frames per second (frames may come less often).
    pub fps: u32,
    /// Average bits per second.
    pub bitrate: u32,
    /// HEVC instead of H.264.
    pub hevc: bool,
}

/// Audio stream settings: 16-bit PCM in, AAC out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioSpec {
    /// Samples per second per channel (44 100 or 48 000).
    pub sample_rate: u32,
    /// 1 or 2.
    pub channels: u16,
}

/// AAC bytes per second (192 kbit/s), one of the encoder's allowed rates.
const AAC_BYTES_PER_SECOND: u32 = 24_000;

fn pack(high: u32, low: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

fn video_common(
    spec: &VideoSpec,
    subtype: &windows::core::GUID,
) -> windows::core::Result<IMFMediaType> {
    // SAFETY: creating an empty media type has no preconditions; every setter below gets
    // pointers to constants that outlive the call.
    unsafe {
        let ty = MFCreateMediaType()?;
        ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        ty.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        ty.SetUINT32(
            &MF_MT_INTERLACE_MODE,
            u32::try_from(MFVideoInterlace_Progressive.0).unwrap_or(2),
        )?;
        ty.SetUINT64(&MF_MT_FRAME_SIZE, pack(spec.width, spec.height))?;
        ty.SetUINT64(&MF_MT_FRAME_RATE, pack(spec.fps, 1))?;
        ty.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
        Ok(ty)
    }
}

/// The encoded video stream in the file.
pub(crate) fn video_out(spec: &VideoSpec) -> windows::core::Result<IMFMediaType> {
    let subtype = if spec.hevc {
        MFVideoFormat_H265
    } else {
        MFVideoFormat_H264
    };
    let ty = video_common(spec, &subtype)?;
    // SAFETY: as in `video_common`.
    unsafe {
        ty.SetUINT32(&MF_MT_AVG_BITRATE, spec.bitrate)?;
        if !spec.hevc {
            ty.SetUINT32(
                &MF_MT_MPEG2_PROFILE,
                u32::try_from(eAVEncH264VProfile_High.0).unwrap_or(100),
            )?;
        }
    }
    Ok(ty)
}

/// BGRA frames going in (top-down rows).
pub(crate) fn video_in(spec: &VideoSpec) -> windows::core::Result<IMFMediaType> {
    let ty = video_common(spec, &MFVideoFormat_RGB32)?;
    // SAFETY: as in `video_common`.
    unsafe {
        ty.SetUINT32(&MF_MT_DEFAULT_STRIDE, spec.width * 4)?;
        ty.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
    }
    Ok(ty)
}

fn audio(
    spec: AudioSpec,
    subtype: &windows::core::GUID,
    bytes_per_second: u32,
) -> windows::core::Result<IMFMediaType> {
    // SAFETY: as in `video_common`.
    unsafe {
        let ty = MFCreateMediaType()?;
        ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        ty.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        ty.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        ty.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, spec.sample_rate)?;
        ty.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, u32::from(spec.channels))?;
        ty.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes_per_second)?;
        Ok(ty)
    }
}

/// The AAC stream in the file.
pub(crate) fn audio_out(spec: AudioSpec) -> windows::core::Result<IMFMediaType> {
    audio(spec, &MFAudioFormat_AAC, AAC_BYTES_PER_SECOND)
}

/// Interleaved 16-bit PCM going in.
pub(crate) fn audio_in(spec: AudioSpec) -> windows::core::Result<IMFMediaType> {
    let block = u32::from(spec.channels) * 2;
    let ty = audio(spec, &MFAudioFormat_PCM, spec.sample_rate * block)?;
    // SAFETY: as in `video_common`.
    unsafe { ty.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, block)? };
    Ok(ty)
}
