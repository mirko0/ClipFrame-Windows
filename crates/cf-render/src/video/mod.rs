//! Screen recording on the GPU: frames from Windows.Graphics.Capture are cropped on the
//! recorder's own Direct3D 11 device and encoded by Media Foundation (hardware H.264/HEVC
//! when available) into MP4, with AAC audio. Also webcam frames and file decoding (video
//! and audio) for the editor, through Media Foundation's source reader.

mod capture;
mod device;
mod pixels;
mod reader;
mod source;
mod types;
mod webcam;
mod writer;

pub use capture::{CaptureSource, CapturedFrame, ScreenCapture, capture_supported};
pub use device::VideoDevice;
pub use reader::{AudioReader, VideoReader};
pub use types::{AudioSpec, VideoSpec};
pub use webcam::{Camera, WebcamReader, cameras};
pub use writer::{Container, Crop, Mp4Writer};

/// The current time in 100 ns units of the `QueryPerformanceCounter` clock: the clock
/// capture frames and audio packets are stamped with.
pub fn now_100ns() -> i64 {
    let mut count = 0;
    let mut frequency = 0;
    // SAFETY: both out-pointers are valid; these calls cannot fail on Windows XP or later.
    unsafe {
        let _ = windows::Win32::System::Performance::QueryPerformanceCounter(&raw mut count);
        let _ = windows::Win32::System::Performance::QueryPerformanceFrequency(&raw mut frequency);
    }
    if frequency <= 0 {
        return 0;
    }
    i64::try_from(i128::from(count) * 10_000_000 / i128::from(frequency)).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::cast_possible_truncation)]

    use std::time::{Duration, Instant};

    use super::*;

    fn primary_monitor() -> isize {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
        // SAFETY: plain query with a valid point.
        unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }.0 as isize
    }

    /// Records two seconds of the primary monitor (640×360 from its top-left) plus a tone,
    /// to the file named by `CF_RECORD_TEST` (default: the temp folder).
    #[test]
    #[ignore = "needs a desktop session and a GPU"]
    fn records_screen_and_audio() {
        let path = std::env::var("CF_RECORD_TEST").map_or_else(
            |_| std::env::temp_dir().join("cf-record-test.mp4"),
            std::path::PathBuf::from,
        );
        let device = VideoDevice::new().unwrap();
        let mut capture =
            ScreenCapture::start(&device, CaptureSource::Monitor(primary_monitor()), true).unwrap();
        let spec = VideoSpec {
            width: 640,
            height: 360,
            fps: 30,
            bitrate: 4_000_000,
            hevc: false,
        };
        let audio = AudioSpec {
            sample_rate: 48_000,
            channels: 2,
        };
        let mut writer = Mp4Writer::create(
            &path,
            Some((&device, spec)),
            Some(audio),
            Container::Fragmented,
        )
        .unwrap();
        let start = now_100ns();
        let until = Instant::now() + Duration::from_secs(2);
        let mut frames = 0;
        while Instant::now() < until {
            if let Some(frame) = capture.next_frame(Duration::from_millis(50)).unwrap() {
                writer
                    .write_frame(&frame, Crop { x: 0, y: 0 }, (frame.time - start).max(0))
                    .unwrap();
                frames += 1;
            } else if frames > 0 {
                writer.repeat_frame(now_100ns() - start).unwrap();
            }
        }
        // Two seconds of a 440 Hz tone.
        let tone: Vec<i16> = (0..96_000)
            .flat_map(|i| {
                let v = ((f64::from(i) * 440.0 * std::f64::consts::TAU / 48_000.0).sin() * 8_000.0)
                    as i16;
                [v, v]
            })
            .collect();
        writer.write_audio(&tone, 0).unwrap();
        writer.finish().unwrap();
        assert!(frames > 0, "no frames captured");
        assert!(std::fs::metadata(&path).unwrap().len() > 1_000);
    }
}
