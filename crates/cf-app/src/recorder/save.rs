//! Finishing a kept recording: `timeline.json`, the history row (a thumbnail plus a link to
//! the project) and the hand-over the settings ask for: the video editor, or a saved MP4
//! with a notification.

use std::path::Path;

use anyhow::Context as _;
use cf_core::capture_request::CaptureRequest;
use cf_core::config::{AfterRecording, Config};
use cf_core::history;
use cf_core::image::Image;
use cf_core::record::timeline::{self, Timeline};
use cf_core::state::AppState;
use cf_core::video::Project;
use cf_render::video::VideoReader;

use super::output::Files;
use crate::video_editor::export::{self, ExportJob, Format, Progress};
use crate::video_editor::media::Media;

/// Size of the history thumbnail.
const THUMB: u32 = 480;

/// Writes `timeline.json` into the project folder.
pub fn write_timeline(files: &Files, timeline: &Timeline) {
    let path = files.project.join(timeline::FILE_NAME);
    let written = timeline
        .to_json()
        .map_err(std::io::Error::other)
        .and_then(|json| std::fs::write(&path, json));
    if let Err(err) = written {
        tracing::warn!("could not write {}: {err}", path.display());
    }
}

/// The first frame of the screen video as a PNG thumbnail (also kept as `thumb.png`).
fn thumbnail(files: &Files) -> anyhow::Result<Vec<u8>> {
    let mut reader = VideoReader::open(&files.screen).context("opening the recording")?;
    let (width, height) = reader.size();
    let mut pixels = Vec::new();
    reader
        .read(&mut pixels)?
        .context("the recording has no frames")?;
    let image = Image::from_bgra(width, height, pixels).context("frame size")?;
    let png = cf_core::encode::png(&image.thumbnail(THUMB, THUMB))?;
    let thumb = files.project.join("thumb.png");
    if let Err(err) = std::fs::write(&thumb, &png) {
        tracing::debug!("could not write {}: {err}", thumb.display());
    }
    Ok(png)
}

/// Adds the recording to the recent captures: its thumbnail, linked to the project.
fn add_to_history(files: &Files) {
    let Some(store) = files.history.as_ref() else {
        return;
    };
    let png = match thumbnail(files) {
        Ok(png) => png,
        Err(err) => {
            tracing::warn!("no thumbnail for the recording: {err:#}");
            return;
        }
    };
    let added = store.add(&png).and_then(|entry| {
        let link = history::video_link(&entry);
        std::fs::write(link, files.project.to_string_lossy().as_bytes())
    });
    if let Err(err) = added {
        tracing::warn!("could not add the recording to the recent captures: {err}");
    }
}

/// Hands a kept recording over; `complete` is false when recording ended on an error.
pub fn deliver(config: &Config, files: &Files, timeline: &Timeline, complete: bool) {
    write_timeline(files, timeline);
    add_to_history(files);
    if config.recording.after_stop == AfterRecording::OpenEditor && open_editor(files) {
        return;
    }
    let saved = if Project::new(timeline).needs_compositing(timeline) {
        composite(files).or_else(|err| {
            tracing::warn!("could not draw the overlays into the video ({err:#}); saving it plain");
            files.publish().map(Path::to_path_buf)
        })
    } else {
        files.publish().map(Path::to_path_buf)
    };
    match saved {
        Ok(video) => {
            tracing::info!(path = %video.display(), complete, "recording saved");
            if config.clipboard.copy_on_capture
                && let Err(err) = cf_platform::clipboard::set_files(std::slice::from_ref(&video))
            {
                tracing::warn!("could not copy the recording: {err}");
            }
            if config.notifications.toast {
                saved_toast(&video, complete);
            }
        }
        Err(err) => {
            tracing::error!("could not save the recording: {err:#}");
            notify("Recording failed", &format!("{err:#}"), None);
        }
    }
}

/// Renders the recording with its layers (clicks, keys, webcam, drawings) into the MP4.
fn composite(files: &Files) -> anyhow::Result<std::path::PathBuf> {
    let (media, project) = Media::load(&files.project)?;
    let job = ExportJob {
        media,
        project,
        format: Format::Mp4,
        out: files.video.clone(),
    };
    let video = export::run(&job, &Progress::default())?;
    crate::capture::cleanup::record_saved(&video);
    Ok(video)
}

/// Asks the capture helper to open the project in the video editor.
fn open_editor(files: &Files) -> bool {
    let state = AppState {
        pending_video: Some(files.project.clone()),
        ..AppState::load(&files.state_file)
    };
    if let Err(err) = state.save(&files.state_file) {
        tracing::error!("could not hand the recording to the editor: {err}");
        return false;
    }
    crate::helper_client::request(CaptureRequest::OpenVideo);
    true
}

/// Below this, recording doesn't start.
const MIN_FREE: u64 = 500 << 20;
/// Below this, a warning is logged (about ten minutes of 1080p).
const LOW_FREE: u64 = 2 << 30;

/// Checks there is room to record.
///
/// # Errors
/// When the drive is nearly full.
pub fn check_space(files: &Files) -> anyhow::Result<()> {
    let Some(free) = cf_platform::record_frame::free_bytes(&files.project) else {
        return Ok(());
    };
    let mb = free >> 20;
    anyhow::ensure!(
        free >= MIN_FREE,
        "only {mb} MB free on the drive of {}",
        files.project.display()
    );
    if free < LOW_FREE {
        tracing::warn!(mb, "little disk space left for recording");
    }
    Ok(())
}

fn saved_toast(video: &Path, complete: bool) {
    let name = video
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let title = if complete {
        "Recording saved"
    } else {
        "Recording saved (it ended early)"
    };
    notify(title, &name, Some(video));
}

/// Shows a notification (failures are only logged).
pub fn notify(title: &str, body: &str, video: Option<&Path>) {
    let toast = cf_platform::toast::Toast {
        title,
        body,
        image: None,
        open: video,
        folder: video.and_then(Path::parent),
    };
    if let Err(err) = cf_platform::toast::show(&toast) {
        tracing::debug!("no notification: {err}");
    }
}
