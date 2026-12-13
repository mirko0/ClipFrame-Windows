//! Annotating a video with the screenshot editor's tools: the annotations showing at the
//! play position are loaded into an [`EditorState`] (in screen-video pixels), edited there,
//! and stored back with their time ranges. Undo is the project's, not the state's.

use cf_core::annotate::{EditorState, Style, Tool};
use cf_core::video::annotations::reconcile;
use cf_core::video::{Project, TimedAnnotation};

/// Tools offered on video (crop, copy-text and similar have no meaning there).
pub const TOOLS: [Tool; 11] = [
    Tool::Select,
    Tool::Arrow,
    Tool::Rect,
    Tool::Ellipse,
    Tool::Line,
    Tool::Text,
    Tool::Step,
    Tool::Pen,
    Tool::Highlighter,
    Tool::Blur,
    Tool::Spotlight,
];

/// The annotations being edited at one moment.
pub struct Session {
    pub state: EditorState,
    /// Indices into the project's annotations of the items in `state`, in order.
    ids: Vec<usize>,
    /// Source time they were loaded at (new items start here).
    at: u64,
    video: (f32, f32),
}

impl Session {
    #[allow(clippy::cast_precision_loss)] // video sizes
    pub fn new(video: (u32, u32)) -> Self {
        let video = (video.0 as f32, video.1 as f32);
        Self {
            state: EditorState::with_canvas(video.0, video.1),
            ids: Vec::new(),
            at: 0,
            video,
        }
    }

    /// Loads the annotations showing at source time `t`, keeping the tool and style.
    pub fn load(&mut self, project: &Project, t: u64) {
        let (tool, style): (Tool, Style) = (self.state.tool(), self.state.style());
        let mut state = EditorState::with_canvas(self.video.0, self.video.1);
        self.ids = project
            .annotations
            .iter()
            .enumerate()
            .filter(|(_, a)| a.is_visible_at(t))
            .map(|(i, _)| i)
            .collect();
        let items = self
            .ids
            .iter()
            .map(|&i| project.annotations[i].item.clone())
            .collect();
        state.add_items(items);
        state.set_tool(tool);
        state.set_style(style);
        self.state = state;
        self.at = t;
    }

    /// Whether the edited items differ from what was loaded.
    pub fn changed(&self, project: &Project) -> bool {
        let items = self.state.document().items();
        items.len() != self.ids.len()
            || items
                .iter()
                .zip(&self.ids)
                .any(|(item, &i)| project.annotations.get(i).is_none_or(|a| a.item != *item))
    }

    /// Stores the edited items back into `project` (source length `duration`); returns
    /// whether anything changed.
    pub fn store(&mut self, project: &mut Project, duration: u64) -> bool {
        if !self.changed(project) {
            return false;
        }
        let old: Vec<TimedAnnotation> = self
            .ids
            .iter()
            .filter_map(|&i| project.annotations.get(i).cloned())
            .collect();
        let edited = reconcile(&old, self.state.document().items(), self.at, duration);
        let mut kept: Vec<TimedAnnotation> = project
            .annotations
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.ids.contains(i))
            .map(|(_, a)| a.clone())
            .collect();
        // The edited items now sit at the end, in the state's order.
        self.ids = (kept.len()..kept.len() + edited.len()).collect();
        kept.extend(edited);
        project.annotations = kept;
        true
    }

    /// Source time the session is at.
    pub const fn at(&self) -> u64 {
        self.at
    }
}
