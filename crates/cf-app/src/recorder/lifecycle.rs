//! What the recording thread is given, and stopping: closing the files and writing
//! the timeline.

use std::sync::Arc;

use cf_core::record::{self, timeline::Timeline};
use cf_platform::ipc;
use cf_render::video::VideoSpec;
use winit::event_loop::ActiveEventLoop;

use super::engine::{AudioSettings, Job};
use super::save::{self, notify};
use super::{Recorder, STOPPED_CODE};

impl Recorder {
    pub(super) fn job(&self) -> Job {
        let recording = &self.config.recording;
        let area = self.fitted.area;
        let (width, height) = (
            u32::try_from(area.width).unwrap_or(0),
            u32::try_from(area.height).unwrap_or(0),
        );
        let fps = recording.frame_rate.fps();
        let high = recording.quality == cf_core::config::VideoQuality::High;
        Job {
            monitor: self.monitor.handle,
            crop: (
                u32::try_from(self.fitted.crop.x).unwrap_or(0),
                u32::try_from(self.fitted.crop.y).unwrap_or(0),
            ),
            video: VideoSpec {
                width,
                height,
                fps,
                bitrate: record::bitrate(width, height, fps, high),
                hevc: recording.hevc,
            },
            cursor: recording.show_cursor,
            file: self.files.screen.clone(),
            audio: self.state.audio.then(|| AudioSettings {
                toggles: Arc::clone(&self.toggles),
                mic_device: recording.microphone_device.clone(),
                folder: self.files.project.clone(),
            }),
        }
    }

    /// Stops recording; keeps the files when `keep`, else deletes them. Then exits.
    pub(super) fn finish(&mut self, event_loop: &ActiveEventLoop, keep: bool) {
        if std::mem::replace(&mut self.finished, true) {
            return;
        }
        self.control.stop();
        // The length as of the stop, not after the encoder has flushed.
        let end = self.control.now_ms();
        let layers = self.live.take().map(|live| live.layers);
        let result = self.engine.take().map_or(Ok(()), |engine| {
            engine
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("the recording thread panicked")))
        });
        let _ = ipc::post_request(ipc::Channel::Tray, STOPPED_CODE);
        let mut timeline = self.timeline(end);
        if let Some(layers) = layers {
            layers.finish(&mut timeline, end);
        }
        let recorded = std::fs::metadata(&self.files.screen).is_ok_and(|m| m.len() > 0);
        if keep && recorded {
            save::deliver(&self.config, &self.files, &timeline, result.is_ok());
        } else {
            self.files.discard();
            if let Err(err) = result {
                notify("Recording failed", &format!("{err:#}"), None);
            }
        }
        event_loop.exit();
    }

    /// The timeline of the recording just stopped at `end` ms, without the layers' logs.
    fn timeline(&self, end: u64) -> Timeline {
        let recording = &self.config.recording;
        let area = self.fitted.area;
        let has = |name: &str| self.files.project.join(name).exists();
        Timeline {
            app_version: env!("CARGO_PKG_VERSION").into(),
            width: u32::try_from(area.width).unwrap_or(0),
            height: u32::try_from(area.height).unwrap_or(0),
            fps: recording.frame_rate.fps(),
            duration_ms: end,
            pauses_ms: self.control.pauses_ms(),
            system_audio: has("system.m4a"),
            microphone: has("mic.m4a"),
            show_clicks: recording.overlays.show_clicks,
            keys: recording.overlays.keys,
            stroke_fade_ms: recording.overlays.drawing_fade_ms(),
            ..Timeline::default()
        }
    }
}
