//! Media Foundation source reader plumbing shared by webcams and file decoding.

use std::mem::ManuallyDrop;
use std::path::Path;

use windows::Win32::Foundation::{E_FAIL, E_POINTER};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaType, IMFSample, IMFSourceReader, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_PD_DURATION, MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READER_FLAG, MF_SOURCE_READER_MEDIASOURCE,
    MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READERF_ERROR, MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromURL,
    MFMediaType_Video, MFVideoFormat_RGB32,
};
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0, PropVariantClear,
};
use windows::Win32::System::Variant::{VT_I8, VT_UI8};
use windows::core::{GUID, HSTRING};

use crate::GpuError;

/// The reader's first video stream.
pub(crate) const FIRST_VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0.cast_unsigned();
/// The reader's first audio stream.
pub(crate) const FIRST_AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0.cast_unsigned();

/// What one `ReadSample` call produced.
#[derive(Debug)]
pub(crate) struct Read {
    /// The sample; `None` for a gap (stream tick) or the end of the stream.
    pub sample: Option<IMFSample>,
    /// The sample's presentation time in 100 ns units.
    pub time: i64,
    /// The stream ended.
    pub end: bool,
    /// The output media type changed: sizes and strides must be read again.
    pub type_changed: bool,
}

/// Attributes with the given `UINT32` values set.
pub(crate) fn attributes(values: &[(GUID, u32)]) -> Result<IMFAttributes, GpuError> {
    let mut attributes = None;
    let count = u32::try_from(values.len()).unwrap_or(u32::MAX).max(1);
    // SAFETY: valid out-pointer; the setters get pointers to values that outlive the call.
    unsafe {
        MFCreateAttributes(&raw mut attributes, count)?;
        let attributes = attributes.ok_or_else(|| windows::core::Error::from(E_POINTER))?;
        for (key, value) in values {
            attributes.SetUINT32(key, *value)?;
        }
        Ok(attributes)
    }
}

/// A synchronous source reader for the file at `path`.
pub(crate) fn open_file(
    path: &Path,
    attributes: &IMFAttributes,
) -> Result<IMFSourceReader, GpuError> {
    // SAFETY: the URL and attributes are valid for the call.
    let reader =
        unsafe { MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), attributes)? };
    Ok(reader)
}

/// Deselects every stream but `stream`.
pub(crate) fn select_only(reader: &IMFSourceReader, stream: u32) -> Result<(), GpuError> {
    // SAFETY: plain setters on a valid reader with the reader's own stream constants.
    unsafe {
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0.cast_unsigned(), false)?;
        reader.SetStreamSelection(stream, true)?;
    }
    Ok(())
}

/// An uncompressed BGRA (RGB32) video type for the reader's output.
pub(crate) fn rgb32() -> Result<IMFMediaType, GpuError> {
    // SAFETY: creating an empty media type has no preconditions; the setters get pointers
    // to constants.
    unsafe {
        let ty = MFCreateMediaType()?;
        ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        ty.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        Ok(ty)
    }
}

/// Reads the next sample of `stream`, blocking until it is decoded.
pub(crate) fn next(reader: &IMFSourceReader, stream: u32) -> Result<Read, GpuError> {
    let mut actual = 0u32;
    let mut flags = 0u32;
    let mut time = 0i64;
    let mut sample = None;
    // SAFETY: every out-pointer is valid for the call; the reader has no async callback, so
    // the call is synchronous.
    unsafe {
        reader.ReadSample(
            stream,
            0,
            Some(&raw mut actual),
            Some(&raw mut flags),
            Some(&raw mut time),
            Some(&raw mut sample),
        )?;
    }
    let has = |flag: MF_SOURCE_READER_FLAG| flags & flag.0.cast_unsigned() != 0;
    if has(MF_SOURCE_READERF_ERROR) {
        return Err(GpuError(E_FAIL.into()));
    }
    Ok(Read {
        sample,
        time,
        end: has(MF_SOURCE_READERF_ENDOFSTREAM),
        type_changed: has(MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED),
    })
}

/// The media's length in 100 ns units, 0 when unknown.
pub(crate) fn duration(reader: &IMFSourceReader) -> i64 {
    // SAFETY: plain getter on a valid reader; the key is a constant.
    let value = unsafe {
        reader.GetPresentationAttribute(
            MF_SOURCE_READER_MEDIASOURCE.0.cast_unsigned(),
            &MF_PD_DURATION,
        )
    };
    let Ok(mut value) = value else { return 0 };
    // SAFETY: `vt` tags which union member is valid; only `uhVal` of a VT_UI8 is read. The
    // value is cleared afterwards (a no-op for integers, but the documented contract).
    let ticks = unsafe {
        let ticks = if value.Anonymous.Anonymous.vt == VT_UI8 {
            value.Anonymous.Anonymous.Anonymous.uhVal
        } else {
            0
        };
        let _ = PropVariantClear(&raw mut value);
        ticks
    };
    i64::try_from(ticks).unwrap_or(0)
}

/// Moves the reader to `time` (100 ns units); decoding restarts at the keyframe before it.
pub(crate) fn seek(reader: &IMFSourceReader, time: i64) -> Result<(), GpuError> {
    let position = PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_I8,
                Anonymous: PROPVARIANT_0_0_0 { hVal: time.max(0) },
                ..Default::default()
            }),
        },
    };
    // SAFETY: a VT_I8 variant owns nothing and outlives the call; the GUID_NULL time
    // format means 100 ns units.
    unsafe { reader.SetCurrentPosition(&GUID::zeroed(), &raw const position)? };
    Ok(())
}
