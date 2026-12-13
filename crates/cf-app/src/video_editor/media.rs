//! A recording project on disk (`<name>.cfrec`): the timeline written by the recorder and
//! the editor's `project.json`, loaded together and saved back.

use std::path::{Path, PathBuf};

use anyhow::Context as _;
use cf_core::record::timeline::{self, Timeline};
use cf_core::video::{Project, project};
use cf_render::video::VideoReader;

/// The recorded files of a project.
#[derive(Debug, Clone)]
pub struct Media {
    /// The project folder.
    pub dir: PathBuf,
    pub timeline: Timeline,
    /// Screen video size.
    pub video: (u32, u32),
    /// `webcam.mp4`, when it was recorded.
    pub webcam: Option<PathBuf>,
}

impl Media {
    /// Loads the project folder `dir`, with its saved edit or a fresh one.
    ///
    /// # Errors
    /// When the screen video is missing or unreadable.
    pub fn load(dir: &Path) -> anyhow::Result<(Self, Project)> {
        let screen = dir.join("screen.mp4");
        let reader =
            VideoReader::open(&screen).with_context(|| format!("opening {}", screen.display()))?;
        let video = reader.size();
        let timeline = read_timeline(dir, &reader);
        drop(reader);
        let project = std::fs::read_to_string(dir.join(project::FILE_NAME))
            .ok()
            .and_then(|text| {
                Project::from_json(&text)
                    .inspect_err(|err| tracing::warn!("project.json is unreadable: {err}"))
                    .ok()
            })
            .unwrap_or_else(|| Project::new(&timeline));
        let webcam = timeline
            .webcam
            .as_ref()
            .map(|w| dir.join(&w.file))
            .filter(|path| path.exists());
        Ok((
            Self {
                dir: dir.to_path_buf(),
                timeline,
                video,
                webcam,
            },
            project,
        ))
    }

    /// The screen video.
    pub fn screen(&self) -> PathBuf {
        self.dir.join("screen.mp4")
    }

    /// The recording's length (ms).
    pub const fn duration(&self) -> u64 {
        self.timeline.duration_ms
    }

    /// The name shown in the title bar (the project folder's name, without `.cfrec`).
    pub fn name(&self) -> String {
        self.dir
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// Writes `project.json`.
    ///
    /// # Errors
    /// When the file can't be written.
    pub fn save(&self, project: &Project) -> anyhow::Result<()> {
        let path = self.dir.join(project::FILE_NAME);
        let json = project.to_json()?;
        std::fs::write(&path, json).with_context(|| format!("writing {}", path.display()))
    }
}

/// The recorder's timeline, or one made from the video alone (recordings from before
/// timelines existed, or a recorder that crashed before writing it).
fn read_timeline(dir: &Path, reader: &VideoReader) -> Timeline {
    let from_file = std::fs::read_to_string(dir.join(timeline::FILE_NAME))
        .ok()
        .and_then(|text| Timeline::from_json(&text).ok())
        .filter(|t| t.duration_ms > 0);
    from_file.unwrap_or_else(|| {
        let (width, height) = reader.size();
        Timeline {
            width,
            height,
            fps: 30,
            duration_ms: u64::try_from(reader.duration() / 10_000).unwrap_or(0),
            system_audio: dir.join("system.m4a").exists(),
            microphone: dir.join("mic.m4a").exists(),
            ..Timeline::default()
        }
    })
}
