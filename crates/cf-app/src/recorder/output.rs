//! Where a recording is written and how it is handed over.
//!
//! Each recording keeps its editable original in a hidden project folder next to the
//! captures, `<captures>\.clipframe\<name>.cfrec\` (`screen.mp4` plus, later, audio tracks
//! and the timeline). The MP4 the user sees, `<captures>\<name>.mp4`, is a hard link to the
//! screen video (same volume, so it costs no space or time) or, failing that, a copy.

use std::path::{Path, PathBuf};

use anyhow::Context as _;
use cf_core::config::Config;
use cf_core::naming::Source;
use cf_platform::paths::AppPaths;

use crate::capture::history::HistoryStore;

/// Hidden folder holding recording projects, inside the captures folder.
const PROJECTS: &str = ".clipframe";

/// The files of one recording.
#[derive(Debug, Clone)]
pub struct Files {
    /// The project folder.
    pub project: PathBuf,
    /// The screen video being recorded.
    pub screen: PathBuf,
    /// The finished MP4 for the user.
    pub video: PathBuf,
    /// Recent captures (`None` when history is off).
    pub history: Option<HistoryStore>,
    /// The app's state file (hands the project to the video editor).
    pub state_file: PathBuf,
}

impl Files {
    /// Picks the names for a recording started now (falls back to ClipFrame's own folder
    /// when the captures folder can't be written).
    ///
    /// # Errors
    /// When neither folder can be created.
    pub fn prepare(config: &Config, paths: &AppPaths, source: &Source) -> anyhow::Result<Self> {
        let dir = config.output.captures_dir(&paths.default_captures_dir);
        let mut files = Self::prepare_in(&dir, config, source).or_else(|err| {
            tracing::warn!(
                "cannot record into {}: {err:#}; using {}",
                dir.display(),
                paths.fallback_captures_dir.display()
            );
            Self::prepare_in(&paths.fallback_captures_dir, config, source)
        })?;
        files.history = (config.history.keep > 0).then(|| HistoryStore {
            dir: paths.history_dir.clone(),
            keep: usize::from(config.history.keep),
        });
        files.state_file.clone_from(&paths.state_file);
        Ok(files)
    }

    fn prepare_in(dir: &Path, config: &Config, source: &Source) -> anyhow::Result<Self> {
        let now = cf_platform::time::local_now();
        let video =
            config
                .output
                .naming()
                .path_with_extension((dir, "mp4"), now, source, Path::exists);
        let folder = video.parent().context("recording folder")?;
        let projects = folder.join(PROJECTS);
        std::fs::create_dir_all(&projects)
            .with_context(|| format!("creating {}", projects.display()))?;
        if let Err(err) = cf_platform::record_frame::hide(&projects) {
            tracing::debug!("could not hide {}: {err}", projects.display());
        }
        let stem = video
            .file_stem()
            .context("recording name")?
            .to_string_lossy()
            .into_owned();
        let project = projects.join(format!("{stem}.cfrec"));
        std::fs::create_dir_all(&project)
            .with_context(|| format!("creating {}", project.display()))?;
        Ok(Self {
            screen: project.join("screen.mp4"),
            project,
            video,
            history: None,
            state_file: PathBuf::new(),
        })
    }

    /// Makes the finished recording available as [`Files::video`].
    ///
    /// # Errors
    /// When neither a link nor a copy can be made.
    pub fn publish(&self) -> anyhow::Result<&Path> {
        if std::fs::hard_link(&self.screen, &self.video).is_err() {
            std::fs::copy(&self.screen, &self.video)
                .with_context(|| format!("copying the recording to {}", self.video.display()))?;
        }
        crate::capture::cleanup::record_saved(&self.video);
        Ok(&self.video)
    }

    /// Deletes everything of a cancelled recording.
    pub fn discard(&self) {
        if let Err(err) = std::fs::remove_dir_all(&self.project) {
            tracing::warn!("could not delete {}: {err}", self.project.display());
        }
    }
}
